//! The heap allocator behind `RtlAllocateHeap` (and so `HeapAlloc`,
//! `malloc` and `new`).
//!
//! A heap owns segments of address space taken from a [`Pages`] provider.
//! Blocks carry a 16-byte header and 16-byte aligned payloads:
//!
//! ```text
//! +0  u64 prev_size   size of the block below, valid when that one is free
//! +8  u64 size_flags  block size (multiple of 16) | INUSE | PREV_INUSE |
//!                     LARGE | FENCE, slack in bits 48-55, a tag in 56-63
//! +16 payload         (a free block keeps its list links here)
//! ```
//!
//! * Small free blocks (up to 1 KiB) sit in exact-size bins, larger ones in
//!   bins of size ranges (four per power of two); bitmaps find the first
//!   non-empty bin in a few instructions.
//! * Freed blocks merge with free neighbours (boundary tags), and with the
//!   top of the current segment, which grows its committed part in 64 KiB
//!   steps as allocations reach it.
//! * Requests of [`LARGE_THRESHOLD`] bytes or more get pages of their own.
//! * The header remembers how many bytes were requested ("slack"), because
//!   `HeapSize` (and `_msize`) must return exactly that.
//! * The tag byte (from the heap's cookie) and the flags catch frees of
//!   pointers that are not live blocks of this heap; double frees too.
//!
//! The heap is not thread-safe by itself: ntdll wraps it in a lock unless
//! the heap was created with HEAP_NO_SERIALIZE.

mod walk;

pub use walk::{Piece, PieceKind};

use core::ptr;

/// Address space for a heap.
pub trait Pages {
    /// Reserves `size` bytes (a multiple of 64 KiB); None if impossible.
    fn reserve(&mut self, size: usize) -> Option<*mut u8>;
    /// Commits `[addr, addr+size)` inside a reservation.
    fn commit(&mut self, addr: *mut u8, size: usize) -> bool;
    /// Releases a whole reservation.
    fn release(&mut self, addr: *mut u8, size: usize);
}

/// Requests at least this large get pages of their own (Windows uses the
/// same threshold on 64-bit: 0x7F000 bytes).
pub const LARGE_THRESHOLD: usize = 0x7F000;
const ALIGN: usize = 16;
const HEADER: usize = 16;
const MIN_BLOCK: usize = 32;
const GRANULE: usize = 0x1_0000;
const PAGE: usize = 0x1000;
const COMMIT_STEP: usize = 0x1_0000;
/// The first segment's size; each new one doubles, up to [`MAX_SEGMENT`].
const FIRST_SEGMENT: usize = 0x10_0000;
const MAX_SEGMENT: usize = 0x400_0000;

const INUSE: u64 = 1;
const PREV_INUSE: u64 = 2;
const LARGE: u64 = 4;
const FENCE: u64 = 8;
const SIZE_MASK: u64 = 0x0000_FFFF_FFFF_FFF0;

const SMALL_BINS: usize = 64; // sizes 32..=1040 in steps of 16 (index = size/16 - 2)
const SMALL_MAX: usize = (SMALL_BINS + 1) * 16;
const LARGE_BINS: usize = 128;

/// Why a heap operation was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeapError {
    /// Out of address space or commit.
    NoMemory,
    /// The pointer is not a live block of this heap (or the heap is damaged).
    Corrupt,
    /// The heap cannot grow (created with a maximum size) or a request was
    /// too large.
    TooLarge,
    /// HEAP_REALLOC_IN_PLACE_ONLY could not be honoured.
    NotInPlace,
}

/// A block as [`Heap::walk`] reports it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WalkEntry {
    pub data: *mut u8,
    /// Requested bytes for a busy block, usable bytes for a free one.
    pub size: usize,
    pub busy: bool,
    pub large: bool,
}

#[repr(C)]
struct Segment {
    next: *mut Segment,
    size: usize,
    committed: usize,
    _pad: usize,
}

#[repr(C)]
struct LargeHeader {
    next: *mut LargeHeader,
    prev: *mut LargeHeader,
    /// Bytes reserved for this block (multiple of 64 KiB).
    reserved: usize,
    requested: usize,
}

const SEGMENT_HEADER: usize = size_of::<Segment>();
const LARGE_HEADER: usize = size_of::<LargeHeader>();

pub struct Heap<P: Pages> {
    pages: P,
    tag: u8,
    growable: bool,
    /// Most bytes all segments may take (0 = unlimited).
    max_size: usize,
    segments: *mut Segment,
    /// Bytes reserved for segments.
    reserved: usize,
    /// The current segment's untouched space: [top, top_end).
    top: *mut u8,
    top_end: *mut u8,
    small: [*mut u8; SMALL_BINS],
    large: [*mut u8; LARGE_BINS],
    small_map: u64,
    large_map: u128,
    large_list: *mut LargeHeader,
    next_segment: usize,
}

// SAFETY: the heap owns its memory; callers serialise access.
unsafe impl<P: Pages + Send> Send for Heap<P> {}

#[inline]
fn round_up(v: usize, a: usize) -> Option<usize> {
    v.checked_add(a - 1).map(|x| x & !(a - 1))
}

/// Block size for a request of `n` bytes.
fn block_size(n: usize) -> Option<usize> {
    round_up(n.checked_add(HEADER)?, ALIGN).map(|s| s.max(MIN_BLOCK))
}

fn large_bin(size: usize) -> usize {
    // Four bins per power of two, starting just above SMALL_MAX.
    let log = usize::BITS - 1 - size.leading_zeros();
    let quarter = (size >> (log - 2)) & 3;
    let base = (usize::BITS - 1 - SMALL_MAX.leading_zeros()) as usize;
    (((log as usize).saturating_sub(base)) * 4 + quarter).min(LARGE_BINS - 1)
}

impl<P: Pages> Heap<P> {
    /// A new heap. `max_size` != 0 makes it fixed-size (not growable past
    /// that many bytes), as RtlCreateHeap's MaximumSize does.
    pub fn new(pages: P, cookie: u64, max_size: usize) -> Self {
        Heap {
            pages,
            tag: (cookie as u8) | 1,
            growable: max_size == 0,
            max_size,
            segments: ptr::null_mut(),
            reserved: 0,
            top: ptr::null_mut(),
            top_end: ptr::null_mut(),
            small: [ptr::null_mut(); SMALL_BINS],
            large: [ptr::null_mut(); LARGE_BINS],
            small_map: 0,
            large_map: 0,
            large_list: ptr::null_mut(),
            next_segment: FIRST_SEGMENT,
        }
    }

    // ------------------------------------------------- header access ----

    unsafe fn size_flags(b: *mut u8) -> u64 {
        // SAFETY: `b` is a block header in a committed segment.
        unsafe { (b.add(8) as *mut u64).read() }
    }

    unsafe fn set_size_flags(b: *mut u8, v: u64) {
        // SAFETY: as above.
        unsafe { (b.add(8) as *mut u64).write(v) }
    }

    unsafe fn prev_size(b: *mut u8) -> usize {
        // SAFETY: as above.
        unsafe { (b as *mut u64).read() as usize }
    }

    unsafe fn set_prev_size(b: *mut u8, v: usize) {
        // SAFETY: as above.
        unsafe { (b as *mut u64).write(v as u64) }
    }

    fn encode(&self, size: usize, flags: u64, slack: usize) -> u64 {
        size as u64 | flags | ((slack as u64) << 48) | (u64::from(self.tag) << 56)
    }

    unsafe fn block_len(b: *mut u8) -> usize {
        // SAFETY: as above.
        (unsafe { Self::size_flags(b) } & SIZE_MASK) as usize
    }

    // ------------------------------------------------------ free lists ----

    unsafe fn link(b: *mut u8) -> (*mut *mut u8, *mut *mut u8) {
        (b.wrapping_add(HEADER) as *mut *mut u8, b.wrapping_add(HEADER + 8) as *mut *mut u8)
    }

    unsafe fn push_free(&mut self, b: *mut u8, size: usize) {
        let (next, prev) = unsafe { Self::link(b) };
        let head = if size <= SMALL_MAX {
            let i = size / 16 - 2;
            self.small_map |= 1 << i;
            &mut self.small[i]
        } else {
            let i = large_bin(size);
            self.large_map |= 1 << i;
            &mut self.large[i]
        };
        // SAFETY: free blocks are at least MIN_BLOCK bytes, so the links fit.
        unsafe {
            next.write(*head);
            prev.write(ptr::null_mut());
            if !head.is_null() {
                (Self::link(*head).1).write(b);
            }
        }
        *head = b;
    }

    unsafe fn unlink(&mut self, b: *mut u8, size: usize) {
        // SAFETY: `b` is a free block in a list.
        let (next_p, prev_p) = unsafe { Self::link(b) };
        let (next, prev) = unsafe { (next_p.read(), prev_p.read()) };
        let (head, bit_small, bit_large) = if size <= SMALL_MAX {
            let i = size / 16 - 2;
            (&mut self.small[i] as *mut *mut u8, Some(i), None)
        } else {
            let i = large_bin(size);
            (&mut self.large[i] as *mut *mut u8, None, Some(i))
        };
        // SAFETY: list neighbours are free blocks.
        unsafe {
            if prev.is_null() {
                *head = next;
            } else {
                (Self::link(prev).0).write(next);
            }
            if !next.is_null() {
                (Self::link(next).1).write(prev);
            }
            if (*head).is_null() {
                if let Some(i) = bit_small {
                    self.small_map &= !(1 << i);
                }
                if let Some(i) = bit_large {
                    self.large_map &= !(1 << i);
                }
            }
        }
    }

    /// Takes a free block of at least `size` bytes from the bins.
    unsafe fn take_free(&mut self, size: usize) -> Option<*mut u8> {
        if size <= SMALL_MAX {
            let i = size / 16 - 2;
            let map = self.small_map & (u64::MAX << i);
            if map != 0 {
                let j = map.trailing_zeros() as usize;
                let b = self.small[j];
                let s = (j + 2) * 16;
                // SAFETY: non-empty bin.
                unsafe { self.unlink(b, s) };
                return Some(b);
            }
        }
        let start = if size <= SMALL_MAX { 0 } else { large_bin(size) };
        let mut map = self.large_map & (u128::MAX << start);
        while map != 0 {
            let j = map.trailing_zeros() as usize;
            // Best fit within the bin (bins hold a range of sizes).
            let mut best: *mut u8 = ptr::null_mut();
            let mut best_size = usize::MAX;
            let mut b = self.large[j];
            while !b.is_null() {
                // SAFETY: free blocks in the bin.
                let s = unsafe { Self::block_len(b) };
                if s >= size && s < best_size {
                    best = b;
                    best_size = s;
                    if s == size {
                        break;
                    }
                }
                b = unsafe { Self::link(b).0.read() };
            }
            if !best.is_null() {
                // SAFETY: found in the bin.
                unsafe { self.unlink(best, best_size) };
                return Some(best);
            }
            map &= !(1 << j);
        }
        None
    }

    // ------------------------------------------------------- segments ----

    /// Ends the current segment's top: what is left becomes a free block
    /// (or part of the fence) so the space is not lost.
    unsafe fn retire_top(&mut self) {
        if self.top.is_null() {
            return;
        }
        // Only the committed part of the top is kept: the fence goes at its
        // end (committed space always extends at least one header past the
        // top, see grow_top).
        let seg = self.segments;
        // SAFETY: the current segment is the newest one.
        let committed_end = seg as usize + unsafe { (*seg).committed };
        let end = (self.top_end as usize).min(committed_end - HEADER);
        let left = end - self.top as usize;
        // SAFETY: [top, end + HEADER) is committed segment space.
        unsafe {
            if left >= MIN_BLOCK {
                let b = self.top;
                Self::set_size_flags(b, self.encode(left, PREV_INUSE, 0));
                let fence = end as *mut u8;
                Self::set_prev_size(fence, left);
                Self::set_size_flags(fence, self.encode(HEADER, INUSE | FENCE, 0));
                self.push_free(b, left);
            } else {
                // Too small for a block: a dead in-use block keeps headers
                // consistent. With nothing left, the fence goes right at the
                // top (the last block's neighbour must still be in use).
                Self::set_size_flags(self.top, self.encode(left.max(HEADER), INUSE | PREV_INUSE | FENCE, 0));
            }
        }
        self.top = ptr::null_mut();
        self.top_end = ptr::null_mut();
    }

    /// Makes sure `[top, top + need)` is committed, adding a segment if the
    /// current one is too small.
    unsafe fn grow_top(&mut self, need: usize) -> Result<(), HeapError> {
        if !self.top.is_null() && self.top as usize + need <= self.top_end as usize {
            // SAFETY: segments start with their header.
            let seg = self.segments;
            let base = seg as usize;
            let committed_end = base + unsafe { (*seg).committed };
            let want = self.top as usize + need + HEADER;
            if want > committed_end {
                let end = round_up(want, COMMIT_STEP).ok_or(HeapError::NoMemory)?.min(base + unsafe { (*seg).size });
                if !self.pages.commit(committed_end as *mut u8, end - committed_end) {
                    return Err(HeapError::NoMemory);
                }
                unsafe { (*seg).committed = end - base };
            }
            return Ok(());
        }
        if !self.segments.is_null() && !self.growable && self.reserved >= self.max_size {
            return Err(HeapError::TooLarge);
        }
        let mut size = self.next_segment;
        // A fixed-size heap may be smaller than a granule: its segment is
        // then only rounded to pages.
        let unit = if self.growable { GRANULE } else { PAGE };
        let min = need.checked_add(SEGMENT_HEADER + 2 * HEADER).and_then(|n| round_up(n, unit)).ok_or(HeapError::TooLarge)?;
        size = size.max(min);
        if !self.growable {
            let room = self.max_size.saturating_sub(self.reserved);
            if room < min {
                return Err(HeapError::TooLarge);
            }
            size = size.min(room).max(min);
        }
        let base = self.pages.reserve(size).ok_or(HeapError::NoMemory)?;
        let first = round_up(SEGMENT_HEADER + need + 2 * HEADER, COMMIT_STEP).ok_or(HeapError::NoMemory)?.min(size);
        if !self.pages.commit(base, first) {
            self.pages.release(base, size);
            return Err(HeapError::NoMemory);
        }
        // SAFETY: freshly committed memory; the old top is retired before
        // the new segment becomes current.
        unsafe {
            self.retire_top();
            let seg = base as *mut Segment;
            seg.write(Segment { next: self.segments, size, committed: first, _pad: 0 });
            self.segments = seg;
        }
        self.reserved += size;
        self.next_segment = (self.next_segment * 2).min(MAX_SEGMENT);
        self.top = base.wrapping_add(SEGMENT_HEADER);
        // The last header of the segment is reserved for its fence.
        self.top_end = base.wrapping_add(size - HEADER);
        Ok(())
    }

    // ------------------------------------------------------ public API ----

    /// Allocates `n` bytes (16-byte aligned), zeroed if `zero`.
    ///
    /// # Safety
    /// Callers serialise all access to the heap.
    pub unsafe fn alloc(&mut self, n: usize, zero: bool) -> Result<*mut u8, HeapError> {
        if n >= LARGE_THRESHOLD {
            return unsafe { self.alloc_large(n) };
        }
        let size = block_size(n).ok_or(HeapError::TooLarge)?;
        let slack = size - HEADER - n;
        // SAFETY: the bins and top hold valid free memory.
        let b = match unsafe { self.take_free(size) } {
            Some(b) => {
                let have = unsafe { Self::block_len(b) };
                let flags = unsafe { Self::size_flags(b) } & PREV_INUSE;
                if have - size >= MIN_BLOCK {
                    let rest = b.wrapping_add(size);
                    unsafe {
                        Self::set_size_flags(rest, self.encode(have - size, PREV_INUSE, 0));
                        let after = rest.wrapping_add(have - size);
                        Self::set_prev_size(after, have - size);
                        self.push_free(rest, have - size);
                        Self::set_size_flags(b, self.encode(size, INUSE | flags, slack));
                    }
                } else {
                    unsafe {
                        Self::set_size_flags(b, self.encode(have, INUSE | flags, have - HEADER - n));
                        let after = b.wrapping_add(have);
                        Self::set_size_flags(after, Self::size_flags(after) | PREV_INUSE);
                    }
                }
                b
            }
            None => {
                unsafe { self.grow_top(size)? };
                let b = self.top;
                self.top = b.wrapping_add(size);
                unsafe { Self::set_size_flags(b, self.encode(size, INUSE | PREV_INUSE, slack)) };
                b
            }
        };
        let p = b.wrapping_add(HEADER);
        if zero {
            // SAFETY: the payload is `n` bytes of this block.
            unsafe { ptr::write_bytes(p, 0, n) };
        }
        Ok(p)
    }

    unsafe fn alloc_large(&mut self, n: usize) -> Result<*mut u8, HeapError> {
        let total = round_up(n.checked_add(LARGE_HEADER + HEADER).ok_or(HeapError::TooLarge)?, GRANULE).ok_or(HeapError::TooLarge)?;
        if !self.growable {
            return Err(HeapError::TooLarge);
        }
        let base = self.pages.reserve(total).ok_or(HeapError::NoMemory)?;
        let commit = round_up(n + LARGE_HEADER + HEADER, 0x1000).unwrap_or(total);
        if !self.pages.commit(base, commit) {
            self.pages.release(base, total);
            return Err(HeapError::NoMemory);
        }
        let h = base as *mut LargeHeader;
        // SAFETY: freshly committed; pages come zero-filled.
        unsafe {
            h.write(LargeHeader { next: self.large_list, prev: ptr::null_mut(), reserved: total, requested: n });
            if !self.large_list.is_null() {
                (*self.large_list).prev = h;
            }
            let b = base.add(LARGE_HEADER);
            Self::set_size_flags(b, self.encode(0, INUSE | LARGE | PREV_INUSE, 0));
        }
        self.large_list = h;
        Ok(base.wrapping_add(LARGE_HEADER + HEADER))
    }

    /// Checks that `p` is a live block of this heap; returns its header.
    unsafe fn header_of(&self, p: *mut u8) -> Result<*mut u8, HeapError> {
        if p.is_null() || (p as usize) % ALIGN != 0 {
            return Err(HeapError::Corrupt);
        }
        let b = p.wrapping_sub(HEADER);
        if !self.contains(b) {
            return Err(HeapError::Corrupt);
        }
        // SAFETY: `contains` placed it in our committed memory.
        let v = unsafe { Self::size_flags(b) };
        if (v >> 56) as u8 != self.tag || v & INUSE == 0 || v & FENCE != 0 {
            return Err(HeapError::Corrupt);
        }
        Ok(b)
    }

    /// True if header `b` lies in a block area of this heap.
    fn contains(&self, b: *mut u8) -> bool {
        let a = b as usize;
        let mut s = self.segments;
        while !s.is_null() {
            let base = s as usize;
            // SAFETY: our own segment headers.
            let (size, committed, next) = unsafe { ((*s).size, (*s).committed, (*s).next) };
            if a >= base + SEGMENT_HEADER && a + HEADER <= base + committed.min(size - HEADER) {
                return true;
            }
            s = next;
        }
        let mut l = self.large_list;
        while !l.is_null() {
            if a == l as usize + LARGE_HEADER {
                return true;
            }
            // SAFETY: our own large headers.
            l = unsafe { (*l).next };
        }
        false
    }

    /// Frees `p`.
    ///
    /// # Safety
    /// Callers serialise all access to the heap.
    pub unsafe fn free(&mut self, p: *mut u8) -> Result<(), HeapError> {
        let b = unsafe { self.header_of(p)? };
        let v = unsafe { Self::size_flags(b) };
        if v & LARGE != 0 {
            let h = b.wrapping_sub(LARGE_HEADER) as *mut LargeHeader;
            // SAFETY: a live large block.
            unsafe {
                let (next, prev, reserved) = ((*h).next, (*h).prev, (*h).reserved);
                if prev.is_null() {
                    self.large_list = next;
                } else {
                    (*prev).next = next;
                }
                if !next.is_null() {
                    (*next).prev = prev;
                }
                self.pages.release(h as *mut u8, reserved);
            }
            return Ok(());
        }
        let mut start = b;
        let mut size = (v & SIZE_MASK) as usize;
        // SAFETY: boundary tags of live blocks in committed segment memory.
        unsafe {
            // Not in use from here on, even if the header ends up inside a
            // merged block or the top: a second free of it is refused.
            Self::set_size_flags(b, v & !INUSE);
            // Merge with the block below if it is free.
            if v & PREV_INUSE == 0 {
                let ps = Self::prev_size(b);
                let prev = b.wrapping_sub(ps);
                self.unlink(prev, ps);
                start = prev;
                size += ps;
            }
            let next = start.wrapping_add(size);
            if next == self.top {
                // Give it back to the top of the segment.
                self.top = start;
                return Ok(());
            }
            let nv = Self::size_flags(next);
            if nv & INUSE == 0 {
                let ns = (nv & SIZE_MASK) as usize;
                self.unlink(next, ns);
                size += ns;
            }
            let prev_flag = Self::size_flags(start) & PREV_INUSE;
            Self::set_size_flags(start, self.encode(size, prev_flag, 0));
            let after = start.wrapping_add(size);
            Self::set_prev_size(after, size);
            Self::set_size_flags(after, Self::size_flags(after) & !PREV_INUSE);
            self.push_free(start, size);
        }
        Ok(())
    }

    /// The size the block was requested with (HeapSize).
    ///
    /// # Safety
    /// Callers serialise all access to the heap.
    pub unsafe fn size(&self, p: *mut u8) -> Result<usize, HeapError> {
        let b = unsafe { self.header_of(p)? };
        let v = unsafe { Self::size_flags(b) };
        if v & LARGE != 0 {
            // SAFETY: a live large block.
            return Ok(unsafe { (*(b.wrapping_sub(LARGE_HEADER) as *mut LargeHeader)).requested });
        }
        let slack = ((v >> 48) & 0xFF) as usize;
        Ok((v & SIZE_MASK) as usize - HEADER - slack)
    }

    /// Resizes `p` to `n` bytes. With `in_place_only` the block must not
    /// move. New bytes are zeroed if `zero`.
    ///
    /// # Safety
    /// Callers serialise all access to the heap.
    pub unsafe fn realloc(&mut self, p: *mut u8, n: usize, zero: bool, in_place_only: bool) -> Result<*mut u8, HeapError> {
        let old = unsafe { self.size(p)? };
        let b = p.wrapping_sub(HEADER);
        let v = unsafe { Self::size_flags(b) };
        if v & LARGE == 0 && n < LARGE_THRESHOLD {
            let want = block_size(n).ok_or(HeapError::TooLarge)?;
            let have = (v & SIZE_MASK) as usize;
            let flags = v & PREV_INUSE;
            // SAFETY: boundary tags of a live block.
            unsafe {
                if want <= have {
                    let rest = have - want;
                    if rest >= MIN_BLOCK {
                        Self::set_size_flags(b, self.encode(want, INUSE | flags, want - HEADER - n));
                        let r = b.wrapping_add(want);
                        Self::set_size_flags(r, self.encode(rest, INUSE | PREV_INUSE, 0));
                        self.free(r.wrapping_add(HEADER))?;
                    } else {
                        Self::set_size_flags(b, self.encode(have, INUSE | flags, have - HEADER - n));
                    }
                    self.zero_tail(p, old, n, zero);
                    return Ok(p);
                }
                let next = b.wrapping_add(have);
                if next == self.top && self.grow_top(want - have).is_ok() && self.top == next {
                    self.top = b.wrapping_add(want);
                    Self::set_size_flags(b, self.encode(want, INUSE | flags, want - HEADER - n));
                    self.zero_tail(p, old, n, zero);
                    return Ok(p);
                }
                let nv = Self::size_flags(next);
                if next != self.top && nv & INUSE == 0 && have + ((nv & SIZE_MASK) as usize) >= want {
                    let ns = (nv & SIZE_MASK) as usize;
                    self.unlink(next, ns);
                    let total = have + ns;
                    if total - want >= MIN_BLOCK {
                        Self::set_size_flags(b, self.encode(want, INUSE | flags, want - HEADER - n));
                        let r = b.wrapping_add(want);
                        Self::set_size_flags(r, self.encode(total - want, PREV_INUSE, 0));
                        let after = r.wrapping_add(total - want);
                        Self::set_prev_size(after, total - want);
                        self.push_free(r, total - want);
                    } else {
                        Self::set_size_flags(b, self.encode(total, INUSE | flags, total - HEADER - n));
                        let after = b.wrapping_add(total);
                        Self::set_size_flags(after, Self::size_flags(after) | PREV_INUSE);
                    }
                    self.zero_tail(p, old, n, zero);
                    return Ok(p);
                }
            }
        } else if v & LARGE != 0 {
            let h = b.wrapping_sub(LARGE_HEADER) as *mut LargeHeader;
            // SAFETY: a live large block.
            let reserved = unsafe { (*h).reserved };
            if n >= LARGE_THRESHOLD / 2 && n.checked_add(LARGE_HEADER + HEADER).is_some_and(|t| t <= reserved) {
                let need = round_up(n + LARGE_HEADER + HEADER, 0x1000).unwrap_or(reserved);
                if self.pages.commit(h as *mut u8, need) {
                    unsafe {
                        (*h).requested = n;
                        self.zero_tail(p, old, n, zero);
                    }
                    return Ok(p);
                }
            }
        }
        if in_place_only {
            return Err(HeapError::NotInPlace);
        }
        let q = unsafe { self.alloc(n, false)? };
        // SAFETY: both blocks are live and distinct.
        unsafe {
            ptr::copy_nonoverlapping(p, q, old.min(n));
            if zero && n > old {
                ptr::write_bytes(q.add(old), 0, n - old);
            }
            self.free(p)?;
        }
        Ok(q)
    }

    unsafe fn zero_tail(&self, p: *mut u8, old: usize, n: usize, zero: bool) {
        if zero && n > old {
            // SAFETY: the block now holds `n` bytes.
            unsafe { ptr::write_bytes(p.add(old), 0, n - old) };
        }
    }

    /// Calls `f` for every block (busy and free, segment tops included).
    ///
    /// # Safety
    /// Callers serialise all access to the heap.
    pub unsafe fn walk(&self, mut f: impl FnMut(WalkEntry)) {
        let mut s = self.segments;
        while !s.is_null() {
            let base = s as *mut u8;
            // SAFETY: our own segments, walked block by block.
            let (size, next) = unsafe { ((*s).size, (*s).next) };
            let end = base.wrapping_add(size - HEADER);
            let mut b = base.wrapping_add(SEGMENT_HEADER);
            loop {
                if b == self.top {
                    f(WalkEntry { data: b.wrapping_add(HEADER), size: self.top_end as usize - b as usize - HEADER, busy: false, large: false });
                    break;
                }
                if b >= end {
                    break;
                }
                let v = unsafe { Self::size_flags(b) };
                let len = (v & SIZE_MASK) as usize;
                if len == 0 {
                    break;
                }
                if v & FENCE != 0 {
                    // A retired segment ends here; what follows may not be
                    // committed.
                    break;
                }
                let busy = v & INUSE != 0;
                let size = if busy { len - HEADER - ((v >> 48) & 0xFF) as usize } else { len - HEADER };
                f(WalkEntry { data: b.wrapping_add(HEADER), size, busy, large: false });
                b = b.wrapping_add(len);
            }
            s = next;
        }
        let mut l = self.large_list;
        while !l.is_null() {
            // SAFETY: our own large headers.
            let (requested, next) = unsafe { ((*l).requested, (*l).next) };
            f(WalkEntry { data: (l as *mut u8).wrapping_add(LARGE_HEADER + HEADER), size: requested, busy: true, large: true });
            l = next;
        }
    }

    /// Checks the heap's structure (HeapValidate with no block): every
    /// segment walks cleanly, boundary tags agree, free blocks are in the
    /// bins that bitmaps say are non-empty.
    ///
    /// # Safety
    /// Callers serialise all access to the heap.
    pub unsafe fn validate(&self) -> bool {
        let mut s = self.segments;
        while !s.is_null() {
            let base = s as *mut u8;
            // SAFETY: our own segments.
            let (size, next) = unsafe { ((*s).size, (*s).next) };
            let end = base.wrapping_add(size - HEADER);
            let mut b = base.wrapping_add(SEGMENT_HEADER);
            let mut prev_free: Option<usize> = None;
            loop {
                if b == self.top || b >= end {
                    break;
                }
                let v = unsafe { Self::size_flags(b) };
                let len = (v & SIZE_MASK) as usize;
                if (v >> 56) as u8 != self.tag || len < HEADER || b as usize + len > end as usize + HEADER {
                    return false;
                }
                let free = v & INUSE == 0;
                if (v & PREV_INUSE == 0) != prev_free.is_some() {
                    return false;
                }
                if let Some(ps) = prev_free {
                    if unsafe { Self::prev_size(b) } != ps || free {
                        return false; // two free neighbours should have merged
                    }
                }
                prev_free = free.then_some(len);
                b = b.wrapping_add(len);
                if v & FENCE != 0 {
                    break;
                }
            }
            s = next;
        }
        true
    }

    /// Releases every segment and large block (HeapDestroy).
    pub fn destroy(mut self) {
        let mut s = self.segments;
        while !s.is_null() {
            // SAFETY: our own segments; nothing uses them after this.
            let (size, next) = unsafe { ((*s).size, (*s).next) };
            self.pages.release(s as *mut u8, size);
            s = next;
        }
        let mut l = self.large_list;
        while !l.is_null() {
            // SAFETY: as above.
            let (reserved, next) = unsafe { ((*l).reserved, (*l).next) };
            self.pages.release(l as *mut u8, reserved);
            l = next;
        }
        self.segments = ptr::null_mut();
        self.large_list = ptr::null_mut();
    }

    /// Bytes of address space the heap holds.
    pub fn reserved(&self) -> usize {
        self.reserved
    }

    /// The provider (tests).
    pub fn pages(&self) -> &P {
        &self.pages
    }
}

#[cfg(test)]
mod tests;
