//! Heap tests: a random model test (every live block keeps its contents and
//! never overlaps another, the structure validates after every step), the
//! HeapSize contract, zeroing, in-place growth, fixed-size heaps, large
//! blocks, bad frees, and a speed comparison with the host's heap.

use super::*;
use std::collections::BTreeMap;

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn VirtualAlloc(addr: *mut u8, size: usize, kind: u32, protect: u32) -> *mut u8;
    fn VirtualFree(addr: *mut u8, size: usize, kind: u32) -> i32;
    fn GetProcessHeap() -> isize;
    fn HeapAlloc(heap: isize, flags: u32, size: usize) -> *mut u8;
    fn HeapFree(heap: isize, flags: u32, p: *mut u8) -> i32;
}

/// Pages from the host's VirtualAlloc, with counters.
#[derive(Default)]
struct HostPages {
    reserved: usize,
    committed: usize,
    releases: usize,
    /// Refuse reservations once this many bytes are reserved (0 = never).
    limit: usize,
}

impl Pages for HostPages {
    fn reserve(&mut self, size: usize) -> Option<*mut u8> {
        if self.limit != 0 && self.reserved + size > self.limit {
            return None;
        }
        // SAFETY: plain reservation.
        let p = unsafe { VirtualAlloc(ptr::null_mut(), size, 0x2000, 0x04) };
        (!p.is_null()).then(|| {
            self.reserved += size;
            p
        })
    }
    fn commit(&mut self, addr: *mut u8, size: usize) -> bool {
        self.committed += size;
        // SAFETY: inside our reservation.
        !unsafe { VirtualAlloc(addr, size, 0x1000, 0x04) }.is_null()
    }
    fn release(&mut self, addr: *mut u8, size: usize) {
        self.reserved -= size;
        self.releases += 1;
        // SAFETY: a whole reservation.
        unsafe { VirtualFree(addr, 0, 0x8000) };
    }
}

fn heap() -> Heap<HostPages> {
    Heap::new(HostPages::default(), 0x5A, 0)
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
}

fn fill(p: *mut u8, n: usize, seed: u8) {
    for i in 0..n {
        // SAFETY: a live block of `n` bytes.
        unsafe { p.add(i).write(seed.wrapping_add(i as u8)) };
    }
}

fn holds(p: *mut u8, n: usize, seed: u8) -> bool {
    // SAFETY: a live block of `n` bytes.
    (0..n).all(|i| unsafe { p.add(i).read() } == seed.wrapping_add(i as u8))
}

#[test]
fn random_operations_keep_every_block_intact() {
    let mut h = heap();
    let mut rng = Rng(0x0123_4567_89AB_CDEF);
    // address -> (size, seed)
    let mut live: BTreeMap<usize, (usize, u8)> = BTreeMap::new();
    for step in 0..60_000 {
        let r = rng.next();
        let size = match r % 100 {
            0..=59 => (r >> 8) as usize % 128,
            60..=89 => (r >> 8) as usize % 4096,
            90..=98 => (r >> 8) as usize % 200_000,
            _ => LARGE_THRESHOLD + (r >> 8) as usize % 1_000_000,
        };
        let seed = (r >> 40) as u8;
        match (r >> 32) % 3 {
            0 if live.len() > 50 => {
                let k = *live.keys().nth((r >> 20) as usize % live.len()).unwrap();
                let (n, s) = live.remove(&k).unwrap();
                assert!(holds(k as *mut u8, n, s), "step {step}: block {k:#x} damaged before free");
                unsafe { h.free(k as *mut u8) }.unwrap();
            }
            1 if !live.is_empty() => {
                let k = *live.keys().nth((r >> 20) as usize % live.len()).unwrap();
                let (n, s) = live.remove(&k).unwrap();
                let q = unsafe { h.realloc(k as *mut u8, size, false, false) }.unwrap() as usize;
                assert!(holds(q as *mut u8, n.min(size), s), "step {step}: realloc lost data");
                fill(q as *mut u8, size, seed);
                live.insert(q, (size, seed));
            }
            _ => {
                let p = unsafe { h.alloc(size, false) }.unwrap();
                assert_eq!(p as usize % 16, 0);
                fill(p, size, seed);
                live.insert(p as usize, (size, seed));
            }
        }
        // No two live blocks overlap.
        if step % 97 == 0 {
            let mut end = 0;
            for (&a, &(n, _)) in &live {
                assert!(a >= end, "step {step}: overlapping blocks at {a:#x}");
                end = a + n;
            }
            assert!(unsafe { h.validate() }, "step {step}: heap structure damaged");
            for (&a, &(n, _)) in &live {
                assert_eq!(unsafe { h.size(a as *mut u8) }.unwrap(), n);
            }
        }
    }
    for (&a, &(n, s)) in &live {
        assert!(holds(a as *mut u8, n, s));
        unsafe { h.free(a as *mut u8) }.unwrap();
    }
    assert!(unsafe { h.validate() });
    let mut busy = 0;
    // The walk stays inside committed memory of every segment, retired ones
    // included (it once stepped past a retired segment's fence).
    unsafe { h.walk(|e| busy += usize::from(e.busy)) };
    assert_eq!(busy, 0, "blocks still busy after freeing everything");
    h.destroy();
}

#[test]
fn heap_size_is_the_requested_size() {
    let mut h = heap();
    for n in [0, 1, 15, 16, 17, 31, 32, 33, 100, 1000, 4096, 100_000, LARGE_THRESHOLD, LARGE_THRESHOLD + 1] {
        let p = unsafe { h.alloc(n, false) }.unwrap();
        assert_eq!(unsafe { h.size(p) }, Ok(n), "size {n}");
        let q = unsafe { h.realloc(p, n / 2, false, false) }.unwrap();
        assert_eq!(unsafe { h.size(q) }, Ok(n / 2), "shrunk from {n}");
        unsafe { h.free(q) }.unwrap();
    }
    h.destroy();
}

#[test]
fn zeroing_and_growing_in_place() {
    let mut h = heap();
    let p = unsafe { h.alloc(64, false) }.unwrap();
    fill(p, 64, 7);
    unsafe { h.free(p) }.unwrap();
    let z = unsafe { h.alloc(64, true) }.unwrap();
    assert!((0..64).all(|i| unsafe { z.add(i).read() } == 0), "HEAP_ZERO_MEMORY");
    // The block below the top grows in place.
    let q = unsafe { h.realloc(z, 5000, true, true) }.unwrap();
    assert_eq!(q, z);
    assert!((0..5000).all(|i| unsafe { q.add(i).read() } == 0), "grown bytes zeroed");
    // A block hemmed in by a busy neighbour cannot grow in place.
    let a = unsafe { h.alloc(32, false) }.unwrap();
    let _b = unsafe { h.alloc(32, false) }.unwrap();
    assert_eq!(unsafe { h.realloc(a, 4096, false, true) }, Err(HeapError::NotInPlace));
    h.destroy();
}

#[test]
fn bad_frees_are_refused() {
    let mut h = heap();
    let p = unsafe { h.alloc(100, false) }.unwrap();
    assert_eq!(unsafe { h.free(p.wrapping_add(16)) }, Err(HeapError::Corrupt), "interior pointer");
    assert_eq!(unsafe { h.free(p.wrapping_add(1)) }, Err(HeapError::Corrupt), "unaligned pointer");
    let mut stack = [0u8; 64];
    assert_eq!(unsafe { h.free(stack.as_mut_ptr().wrapping_add(16)) }, Err(HeapError::Corrupt), "foreign memory");
    assert_eq!(unsafe { h.free(ptr::null_mut()) }, Err(HeapError::Corrupt));
    unsafe { h.free(p) }.unwrap();
    assert_eq!(unsafe { h.free(p) }, Err(HeapError::Corrupt), "double free");
    let big = unsafe { h.alloc(LARGE_THRESHOLD, false) }.unwrap();
    unsafe { h.free(big) }.unwrap();
    assert_eq!(unsafe { h.free(big) }, Err(HeapError::Corrupt), "double free of a large block");
    // Another heap's block.
    let mut other = Heap::new(HostPages::default(), 0x33, 0);
    let o = unsafe { other.alloc(10, false) }.unwrap();
    assert_eq!(unsafe { h.free(o) }, Err(HeapError::Corrupt));
    assert!(unsafe { h.validate() });
    h.destroy();
    other.destroy();
}

#[test]
fn fixed_size_heaps_do_not_grow() {
    let mut h = Heap::new(HostPages::default(), 1, 0x2_0000);
    let mut n = 0;
    while unsafe { h.alloc(1000, false) }.is_ok() {
        n += 1;
        assert!(n < 1000, "a 128 KiB heap held too much");
    }
    assert!(n > 50, "only {n} blocks fit");
    assert_eq!(unsafe { h.alloc(LARGE_THRESHOLD, false) }, Err(HeapError::TooLarge));
    assert!(h.reserved() <= 0x2_0000);
    h.destroy();
}

#[test]
fn freed_memory_is_reused_and_returned() {
    let mut h = heap();
    for _ in 0..50 {
        let v: Vec<_> = (0..1000).map(|i| unsafe { h.alloc(16 + i % 300, false) }.unwrap()).collect();
        for p in v {
            unsafe { h.free(p) }.unwrap();
        }
    }
    assert!(h.reserved() <= FIRST_SEGMENT, "{} bytes reserved for a 160 KB working set", h.reserved());
    let big: Vec<_> = (0..10).map(|_| unsafe { h.alloc(2 << 20, false) }.unwrap()).collect();
    for p in big {
        unsafe { h.free(p) }.unwrap();
    }
    assert_eq!(h.pages().releases, 10, "large blocks go back to the system");
    h.destroy();
}

#[test]
fn out_of_address_space_is_an_error() {
    let mut h = Heap::new(HostPages { limit: 4 << 20, ..Default::default() }, 9, 0);
    let mut got = 0usize;
    loop {
        match unsafe { h.alloc(100_000, false) } {
            Ok(_) => got += 1,
            Err(e) => {
                assert_eq!(e, HeapError::NoMemory);
                break;
            }
        }
        assert!(got < 100);
    }
    assert!(unsafe { h.validate() });
    h.destroy();
}

#[test]
#[ignore]
fn speed_against_the_host_heap() {
    use std::time::Instant;
    let sizes: Vec<usize> = {
        let mut r = Rng(42);
        (0..200_000).map(|_| (r.next() % 256) as usize + 8).collect()
    };
    let mut h = heap();
    let t = Instant::now();
    for round in 0..5 {
        let v: Vec<_> = sizes.iter().map(|&s| unsafe { h.alloc(s, false) }.unwrap()).collect();
        for (i, p) in v.into_iter().enumerate() {
            if (i + round) % 2 == 0 {
                unsafe { h.free(p) }.unwrap();
            }
        }
    }
    let ours = t.elapsed();
    let host = unsafe { GetProcessHeap() };
    let t = Instant::now();
    for round in 0..5 {
        let v: Vec<_> = sizes.iter().map(|&s| unsafe { HeapAlloc(host, 0, s) }).collect();
        for (i, p) in v.into_iter().enumerate() {
            if (i + round) % 2 == 0 {
                unsafe { HeapFree(host, 0, p) };
            }
        }
    }
    let theirs = t.elapsed();
    println!("1M allocations and 500k frees: OpOS heap {ours:?}, Windows heap {theirs:?} (no locking in ours)");
}

/// A segment used up to its last byte still ends in a fence: freeing its
/// last block must not read past it.
#[test]
fn a_segment_filled_exactly_keeps_its_fence() {
    let mut h = heap();
    // SAFETY: a heap used by this thread only.
    unsafe {
        // The first segment (1 MiB) holds exactly these three blocks.
        let a = h.alloc(0x7EFE0, false).unwrap();
        let b = h.alloc(0x7EFE0, false).unwrap();
        let c = h.alloc(0x1FE0, false).unwrap();
        // This one needs a new segment.
        let d = h.alloc(16, false).unwrap();
        assert!(h.validate());
        assert_eq!(h.free(c), Ok(()));
        assert!(h.validate());
        for p in [a, b, d] {
            assert_eq!(h.free(p), Ok(()));
        }
        assert!(h.validate());
    }
    h.destroy();
}

/// Growing a large block to a size near the top of the address space
/// fails (the size must not wrap around).
#[test]
fn huge_resizes_of_large_blocks_fail() {
    let mut h = heap();
    // SAFETY: as above.
    unsafe {
        let p = h.alloc(LARGE_THRESHOLD, false).unwrap();
        for n in [usize::MAX, usize::MAX - 20, usize::MAX - 0x2000] {
            assert!(h.realloc(p, n, false, false).is_err(), "resizing to {n:#x} succeeded");
            assert!(h.realloc(p, n, true, true).is_err(), "resizing to {n:#x} in place succeeded");
        }
        assert_eq!(h.size(p), Ok(LARGE_THRESHOLD));
        assert_eq!(h.free(p), Ok(()));
    }
    h.destroy();
}

/// A fixed-size heap smaller than 64 KiB can still allocate (as
/// HeapCreate(0, 0, 0x1000) can on Windows).
#[test]
fn small_fixed_size_heaps_allocate() {
    for max in [0x1000, 0x2000, 0x8000] {
        let mut h = Heap::new(HostPages::default(), 1, max);
        // SAFETY: as above.
        unsafe {
            let p = h.alloc(16, false);
            assert!(p.is_ok(), "a {max:#x} byte heap refused 16 bytes");
            assert!(h.validate());
            assert_eq!(h.free(p.unwrap()), Ok(()));
        }
        assert!(h.reserved() <= max);
        h.destroy();
    }
}

/// Many small blocks, then all freed: segments end in every possible way
/// (this found the missing fence of an exactly full segment).
#[test]
fn many_small_blocks_then_all_freed() {
    for seed in 1..60u64 {
        let mut h = heap();
        let mut r = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let mut live = Vec::new();
        // SAFETY: as above.
        unsafe {
            for _ in 0..40_000 {
                live.push(h.alloc((r.next() % 200) as usize, false).unwrap());
            }
            for p in live.into_iter().rev() {
                assert_eq!(h.free(p), Ok(()), "seed {seed}");
            }
            assert!(h.validate(), "seed {seed}");
        }
        h.destroy();
    }
}

/// Going through a heap piece by piece meets the blocks that `walk` meets, in
/// segments that are accounted for to the last byte.
#[test]
fn pieces_are_the_whole_heap() {
    for seed in 1..40u64 {
        let mut h = heap();
        let mut r = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let mut live = Vec::new();
        // SAFETY: as above.
        unsafe {
            for _ in 0..3000 {
                if r.next() % 3 == 0 && !live.is_empty() {
                    let p = live.swap_remove(r.next() as usize % live.len());
                    assert_eq!(h.free(p), Ok(()));
                } else {
                    let most = if r.next() % 200 == 0 { 2_000_000 } else { 3000 };
                    live.push(h.alloc((r.next() % most) as usize, false).unwrap());
                }
            }
            let (mut busy, mut most_free, mut reserved) = (Vec::new(), 0, 0);
            let mut at = ptr::null_mut();
            while let Some(piece) = h.piece_after(at) {
                at = piece.data;
                match piece.kind {
                    PieceKind::Busy => {
                        assert_eq!(h.size(piece.data), Ok(piece.size), "seed {seed}");
                        busy.push(piece.data);
                    }
                    PieceKind::Free => most_free = piece.size.max(most_free),
                    PieceKind::Uncommitted => {}
                    PieceKind::Segment { committed, uncommitted, first, last } => {
                        reserved += committed + uncommitted;
                        assert!(piece.data < first && first < last, "seed {seed}");
                    }
                }
            }
            assert_eq!(reserved, h.reserved(), "seed {seed}");
            assert_eq!(most_free, h.largest_free(), "seed {seed}");
            busy.sort_unstable();
            live.sort_unstable();
            assert_eq!(busy, live, "seed {seed}");
        }
        h.destroy();
    }
}
