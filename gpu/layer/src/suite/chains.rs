//! A window's pictures, over a system whose compositor is the test.

use super::Make;
use super::rig::*;
use crate::sync::Thread;
use opos_gputypes::backend::Point;
use opos_gputypes::*;
use opos_winabi::gpu::QUEUE_GRAPHICS;

pub fn turns(make: Make) {
    let (device, watch) = watched(make);
    let mut chain = device.chain(0x1234, 100, 50, Format::Bgra8Unorm, 3).unwrap();
    let new = watch.chains.lock()[0];
    assert_eq!((new.window, new.width, new.height, new.format, new.buffers), (0x1234, 100, 50, 87, 3));
    assert!(new.stride >= 400 && new.stride.is_multiple_of(64));
    assert!(new.memory[..3].iter().all(|&m| m != 0) && new.memory[3] == 0);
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
