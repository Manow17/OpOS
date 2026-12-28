//! A window's pictures, over a system whose compositor is the test.

use super::Make;
use super::rig::*;
use crate::sync::Thread;
use alloc::vec::Vec;
use opos_gputypes::backend::Point;
use opos_gputypes::*;
use opos_winabi::gpu::{MAX_BUFFERS, MAX_RECTS, QUEUE_GRAPHICS};

pub fn turns(make: Make) {
    let (device, watch) = watched(make);
    let mut chain = device.chain(0x1234, 100, 50, Format::Bgra8Unorm, 3).unwrap();
    let new = watch.chains.lock()[0];
    assert_eq!((new.window, new.width, new.height, new.format, new.buffers), (0x1234, 100, 50, 87, 3));
    assert!(new.stride >= 400 && new.stride.is_multiple_of(64));
    assert!(new.memory[..3].iter().all(|&m| m != 0) && new.memory[3..].iter().all(|&m| m == 0));
    // A shader can read a picture, and write it.
    for write in [false, true] {
        let mut view = texture_view(chain.texture(0), Format::Bgra8Unorm);
        if let ViewDesc::Texture { write: w, .. } = &mut view {
            *w = write;
        }
        device.pack_view(&view).unwrap();
    }
    let ready = device.fence(0).unwrap();
    // The compositor's side of the chain's fence, whose handle is the chain's.
    let system = ready.inner.core.system.clone();
    let released = move |serial| Point { fence: new.released, value: serial };
    let queue = device.queue(QUEUE_GRAPHICS).unwrap();

    // Three pictures that nobody has seen, then no more.
    assert_eq!((chain.next(), chain.next(), chain.next()), (Ok(0), Ok(1), Ok(2)));
    const TAKEN: Error = Error::Invalid("every picture but the one on the screen is taken");
    const NOT_GIVEN: Error = Error::Invalid("a present of a picture `next` did not give");
    assert_eq!(chain.next(), Err(TAKEN));
    assert_eq!(chain.present(3, (&ready, 1), 1), Err(NOT_GIVEN));
    // Drawn, and presented once that is done.
    let mut list = device.list(QUEUE_GRAPHICS, crate::Hold::Everything);
    let picture = chain.texture(0).clone();
    list.push(Command::ClearColor { target: attachment(&picture, 0, 0), color: [1.0; 4], areas: [].into() });
    list.push(Command::Barrier { buffer: None, texture: Some(picture), before: Use::Target, after: Use::Screen });
    let list = list.finish().unwrap();
    queue.submit(&[&list], &[], &[(&ready, 1)]).unwrap();
    chain.present(0, (&ready, 1), 2).unwrap();
    let p = watch.presents.lock()[0];
    assert_eq!((p.chain, p.buffer, p.interval, p.serial, p.ready.fence, p.ready.value, p.count), (1, 0, 2, 1, ready.handle(), 1, 0));
    assert_eq!(chain.present(0, (&ready, 1), 1), Err(NOT_GIVEN));
    // The one on the screen does not come back before another is presented.
    assert_eq!(chain.next(), Err(TAKEN));
    chain.present(1, (&ready, 1), 1).unwrap();
    system.signal(released(1)).unwrap();
    assert_eq!(chain.next(), Ok(0));
    chain.present(2, (&ready, 1), 1).unwrap();
    chain.present(0, (&ready, 1), 1).unwrap();
    // Picture 1 (serial 2) is next; the compositor lets go of it later.
    let end = Thread::start(move || {
        assert_eq!(system.wait(&[released(u64::MAX)], true, 300_000), Ok(false));
        system.signal(released(2)).unwrap();
    });
    assert_eq!(chain.next(), Ok(1));
    drop(end);
    assert_eq!(watch.presents.lock().last().map(|p| p.serial), Some(4));

    queue.idle().unwrap();
    drop((chain, ready, queue, list, device));
    watch.assert_over();
}

/// As many pictures as a chain takes, and how many presents never wait.
pub fn room(make: Make) {
    let (device, watch) = watched(make);
    const MOST: u32 = MAX_BUFFERS as u32;
    for wrong in [0, 1, MOST + 1] {
        assert!(device.chain(1, 64, 64, Format::Bgra8Unorm, wrong).is_err());
    }
    let mut chain = device.chain(1, 64, 64, Format::Bgra8Unorm, MOST).unwrap();
    assert_eq!(watch.chains.lock().last().map(|c| c.memory.iter().filter(|m| **m != 0).count()), Some(MAX_BUFFERS));
    let ready = device.fence(1).unwrap();
    // The compositor's books: the serial on the screen, and those before it
    // that left. Four may wait behind it.
    let (mut presented, mut shown) = (0_u64, 0_u64);
    let mut n = Random(3);
    for _ in 0..500 {
        let waiting = presented - shown;
        let room = u64::from(chain.room());
        assert!(room + waiting <= 4, "{room} promised with {waiting} waiting");
        // Exact as soon as something has left the screen.
        assert!(shown < 2 || room + waiting == 4);
        if n.below(2) == 0 && room > 0 {
            // (Fewer pictures than places: `next` would wait for one.)
            let Some(buffer) = (presented - shown.saturating_sub(1) < u64::from(MOST)).then(|| chain.next().unwrap()) else { continue };
            chain.present(buffer, (&ready, 1), 1).unwrap();
            presented += 1;
        } else if shown < presented {
            shown += 1;
            chain.released().signal(shown - 1).unwrap();
        }
    }
    assert!(presented > 50);
    drop((chain, ready, device));
    watch.assert_over();
}

/// What changed reaches the kernel inside the picture, and in few enough
/// rectangles.
pub fn damage(make: Make) {
    let (device, watch) = watched(make);
    let mut chain = device.chain(1, 100, 50, Format::Bgra8Unorm, 2).unwrap();
    let ready = device.fence(1).unwrap();
    let mut told = |damage: &[[i32; 4]]| {
        let buffer = chain.next().unwrap();
        chain.present_part(buffer, (&ready, 1), 1, damage).unwrap();
        let p = *watch.presents.lock().last().unwrap();
        chain.released().signal(p.serial).unwrap();
        assert!(p.damage[p.count as usize..].iter().all(|r| *r == [0; 4]));
        p.damage[..p.count as usize].to_vec()
    };
    let none: Vec<[i32; 4]> = Vec::new();
    assert_eq!(told(&[]), none);
    assert_eq!(told(&[[1, 2, 3, 4], [-5, -5, 500, 10]]), [[1, 2, 3, 4], [0, 0, 100, 10]]);
    // Nothing inside: said as anywhere, which is never too little.
    assert_eq!(told(&[[100, 0, 120, 50], [5, 5, 5, 9], [9, 9, 1, 1]]), none);
    let row = |i: usize| [2 * i as i32, 10, 2 * i as i32 + 1, 11 + i as i32];
    let most: Vec<_> = (0..MAX_RECTS).map(row).collect();
    assert_eq!(told(&most), most);
    let more: Vec<_> = (0..MAX_RECTS + 1).map(row).collect();
    assert_eq!(told(&more), [[0, 10, 2 * MAX_RECTS as i32 + 1, 11 + MAX_RECTS as i32]]);
    drop((chain, ready, device));
    watch.assert_over();
}
