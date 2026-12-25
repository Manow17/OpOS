use super::*;
use crate::tests::{Random, device};
use std::vec::Vec;

/// A GPU that is some frames behind: nothing it may still read is given out.
#[test]
fn slices_are_nobodys_until_they_were_read() {
    let device = device();
    let pool = Pool::new(&device, 1 << 20);
    let mut ring = Ring::new(&pool, 10_000);
    let mut r = Random(3);
    // What the GPU may read: from where to where, and until which value.
    let mut live: Vec<(u64, u64, u64)> = Vec::new();
    let mut memories = std::collections::BTreeSet::new();
    for done in 1..=2000_u64 {
        for _ in 0..r.below(8) {
            let align = 1 << r.below(13);
            let size = if r.below(50) == 0 { 20_000 } else { u64::from(1 + r.below(3000)) };
            let slice = ring.take(size, align).unwrap();
            let start = slice.buffer.memory.address + slice.buffer.offset;
            assert_eq!((start % align, slice.buffer.size), (0, size));
            assert!(slice.buffer.offset + size <= slice.buffer.memory.size);
            // SAFETY: the slice's own bytes.
            unsafe {
                assert_eq!(slice.cpu, slice.buffer.memory.cpu.add(slice.buffer.offset as usize));
                slice.cpu.write_bytes(1, size as usize);
            }
            assert!(live.iter().all(|&(from, to, _)| start + size <= from || to <= start), "{done}: a slice that is still read");
            live.push((start, start + size, done));
            memories.insert(slice.buffer.memory.handle);
        }
        ring.close(done);
        let reached = done.saturating_sub(3);
        ring.reached(reached);
        live.retain(|l| l.2 > reached);
    }
    // Blocks go round: about as many as three frames need, and those of the
    // large slices, whose handles may come again.
    assert!(memories.len() < 400, "{}", memories.len());
    assert!(ring.free.len() <= ring.keep && ring.keep < 16);
}

#[test]
fn a_block_under_way_is_used_on() {
    let pool = Pool::new(&device(), 1 << 20);
    let mut ring = Ring::new(&pool, 4096);
    let first = ring.take(16, 16).unwrap();
    ring.close(1);
    let second = ring.take(16, 256).unwrap();
    assert_eq!((second.buffer.memory.handle, second.buffer.offset), (first.buffer.memory.handle, first.buffer.offset + 256));
    // One block holds slices of two values: it waits for the later one.
    ring.take(4000, 4).unwrap();
    ring.close(2);
    ring.reached(1);
    assert!(ring.free.is_empty());
    ring.reached(2);
    assert_eq!(ring.free.len(), 1);
    for (size, align) in [(0, 1), (1, 0), (1, 3), (1, 8192), (u64::MAX, 1)] {
        assert!(ring.take(size, align).is_err());
    }
}
