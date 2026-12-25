//! Memory out of a pool: few handles, no two pieces in one place, and each
//! goes back when nobody uses it any more.

use super::Make;
use super::rig::*;
use crate::{Hold, Pool};
use alloc::collections::BTreeMap;
use alloc::sync::Arc;
use alloc::vec::Vec;
use opos_gputypes::usage::*;
use opos_gputypes::*;
use opos_winabi::gpu::QUEUE_COPY;

const PIECE: u64 = 65536;

/// As many textures as a large game has, on the host; memory is short in a
/// virtual machine.
pub fn many(make: Make) {
    const COUNT: usize = if cfg!(test) { 10_000 } else { 1_000 };
    let (device, watch) = watched(make);
    let pool = Pool::new(&device, 16 << 20);
    let mut n = Random(5);
    let textures: Vec<Texture> = (0..COUNT)
        .map(|_| pool.texture(&TextureDesc { mips: 1 + n.below(4) as u32, ..flat(Format::Rgba8Unorm, 8 << n.below(4), 8 << n.below(4), SAMPLED) }).unwrap())
        .collect();
    let handles = watch.opened_now();
    assert!(handles < 500 * COUNT / 10_000, "{handles} handles");
    let (used, taken) = pool.trim();
    assert_eq!(used, COUNT as u64 * PIECE);
    assert!(used <= taken && taken < used + (16 << 20));
    let mut places: Vec<(u64, u64)> = textures.iter().map(|t| (t.memory.address, t.memory.size)).collect();
    places.sort_unstable();
    assert!(places.windows(2).all(|w| w[0].0 + w[0].1 <= w[1].0), "two textures in one place");
    // Lists use them like any other.
    let list = |hold| {
        let mut l = device.list(QUEUE_COPY, hold);
        for pair in textures.windows(2).step_by(100) {
            l.push(Command::CopyTexture { from: part(&pair[0], 0, 0), area: area(0, 0, 8, 8), to: part(&pair[1], 0, 0), at: [0; 3] });
        }
        l.finish().unwrap()
    };
    let queue = device.queue(QUEUE_COPY).unwrap();
    queue.submit(&[&list(Hold::Everything), &list(Hold::Nothing)], &[], &[]).unwrap();
    queue.idle().unwrap();
    drop(textures);
    drop(queue);
    assert_eq!(pool.trim(), (0, 0));
    assert_eq!(watch.live(), 0);
    drop((pool, device));
    watch.assert_over();
}

/// Pieces taken and given back at random, against plain books.
pub fn random(make: Make) {
    let (device, watch) = watched(make);
    let block = 16 * PIECE;
    let pool = Pool::new(&device, block - 1);
    let mut n = Random(0x77);
    // By address: the size, the number it is full of, and its owner.
    let mut have: BTreeMap<u64, (u64, u8, Buffer)> = BTreeMap::new();
    for turn in 0..3000 {
        if n.below(5) < if turn / 500 % 2 == 0 { 3 } else { 2 } {
            let size = match n.below(8) {
                0 => block / 4 + 1 + n.below(3) as u64 * PIECE,
                1 => 1,
                _ => 1 + n.below(4 * PIECE as usize) as u64,
            };
            let b = pool.buffer(size).unwrap();
            let own = size > block / 4;
            assert_eq!((b.offset, b.size, b.memory.handle != 0), (0, size, own));
            assert_eq!(b.memory.size, size.next_multiple_of(if own { 4096 } else { PIECE }));
            let (at, end) = (b.memory.address, b.memory.address + b.memory.size);
            assert!(own || at.is_multiple_of(4096));
            assert!(have.range(..end).next_back().is_none_or(|(before, (size, ..))| before + size <= at), "two in one place");
            // SAFETY: the buffer's own memory.
            let bytes = unsafe { core::slice::from_raw_parts_mut(b.memory.cpu, b.memory.size as usize) };
            assert!(bytes.iter().all(|b| *b == 0), "new memory is not zero");
            bytes.fill(turn as u8 | 1);
            have.insert(at, (b.memory.size, turn as u8 | 1, b));
        } else if !have.is_empty() {
            let at = *have.keys().nth(n.below(have.len())).unwrap();
            let (size, full, b) = have.remove(&at).unwrap();
            // SAFETY: as above.
            let bytes = unsafe { core::slice::from_raw_parts(b.memory.cpu, size as usize) };
            assert!(bytes.iter().all(|b| *b == full), "somebody else wrote here");
            // Its address is known while it lives, and not after.
            let at = |address, size| device.inner.core.find(address, size).is_some();
            let (address, end) = (b.memory.address, b.memory.address + size);
            assert!(at(address, size) && at(end - 1, 1) && !at(address, size + 1));
            drop(b);
            assert!(!at(address, 1) && !at(end - 1, 1));
        }
        if n.below(100) == 0 {
            let used = have.values().map(|(size, ..)| size).sum();
            let (told, taken) = pool.trim();
            assert_eq!(told, used);
            assert_eq!(taken, watch.live_bytes());
        }
    }
    drop(have);
    assert_eq!(pool.trim(), (0, 0));
    // Without room the empty blocks go first, whatever still lies in a queue.
    let filled: Vec<Buffer> = (0..16).map(|_| pool.buffer(1).unwrap()).collect();
    drop(filled);
    *watch.room.lock() = Some(1);
    let large = pool.buffer(block).unwrap();
    assert_eq!(pool.buffer(1).err(), Some(Error::NoMemory));
    drop(large);
    assert!(pool.buffer(1).is_ok());
    assert_eq!(pool.buffer(0).err(), Some(Error::Invalid("memory of no bytes")));
    drop((pool, device));
    watch.assert_over();
}

/// A list holds pieces, pieces hold their block, and the pool may go first.
pub fn lifetimes(make: Make) {
    let (device, watch) = watched(make);
    let pool = Pool::new(&device, 4 * PIECE);
    let (queue, gate) = (device.queue(QUEUE_COPY).unwrap(), device.fence(0).unwrap());
    let one = pool.buffer(PIECE).unwrap();
    let address = one.memory.address;
    let mut l = device.list(QUEUE_COPY, Hold::Everything);
    l.push(Command::FillBuffer { to: one.clone(), value: 1 });
    queue.submit(&[&l.finish().unwrap()], &[(&gate, 1)], &[]).unwrap();
    drop(one);
    // Still in use: nobody gets it before the run is over.
    let two = pool.buffer(PIECE).unwrap();
    assert_ne!(two.memory.address, address);
    gate.signal(1).unwrap();
    queue.idle().unwrap();
    let three = pool.buffer(PIECE).unwrap();
    assert_eq!(three.memory.address, address);
    // What the screen shows has a handle of its own, at its start.
    let screen = pool.texture(&flat(Format::Bgra8Unorm, 16, 16, TARGET | SCREEN)).unwrap();
    assert!(screen.memory.handle != 0 && screen.offset == 0 && watch.live() == 2);
    drop((screen, queue, gate));
    assert_eq!(watch.live(), 1);
    let other = pool.clone();
    drop((pool, device));
    let four = Arc::new(other.buffer(1).unwrap());
    drop((other, two, three));
    watch.assert_well();
    assert_eq!(watch.live(), 1);
    // SAFETY: a byte of the last piece, whose pool is gone.
    unsafe { four.memory.cpu.write(1) };
    drop(four);
    watch.assert_over();
}
