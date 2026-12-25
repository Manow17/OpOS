//! Shaders are compiled once, by whoever needs them first, and let go of
//! with their last user.

use super::Make;
use super::rig::*;
use super::shaders;
use crate::sync::Thread;
use alloc::sync::Arc;
use alloc::vec::Vec;
use opos_gputypes::*;

pub fn once(make: Make) {
    let r = Arc::new(Rig::new(make));
    let count = || r.watch.codes.lock().len();
    let before = count();
    let (vertex, pixel) = (shaders::vertex(), shaders::pixel(1));
    // Eight threads at once, some ahead and some for a pipeline.
    let threads: Vec<Thread> = (0..8)
        .map(|i| {
            let (r, vertex, pixel) = (r.clone(), vertex.clone(), pixel.clone());
            let work = move || {
                if i % 2 == 0 {
                    r.device.prepare(&vertex).unwrap();
                    r.device.prepare(&pixel).unwrap();
                } else {
                    r.graphics(|d| (d.vertex, d.pixel, d.targets[0].mask) = (vertex, Some(pixel), i)).unwrap();
                }
            };
            Thread::start(work).unwrap()
        })
        .collect();
    drop(threads);
    assert_eq!(count(), before + 2);
    // The same words in another Arc are another shader.
    r.device.prepare(&shaders::vertex()).unwrap();
    assert_eq!(count(), before + 3);
    let compute = shaders::compute([4, 4, 1]);
    r.device.prepare(&compute).unwrap();
    for _ in 0..3 {
        r.device.compute(&ComputeDesc { shader: compute.clone() }).unwrap();
    }
    assert_eq!(count(), before + 4);
    // A bad one is refused each time, and one that found no room is not lost.
    let bad = shaders::past_the_root(0, 79);
    for _ in 0..2 {
        assert!(matches!(r.device.prepare(&bad), Err(Error::Shader(_))));
    }
    let late = shaders::store();
    *r.watch.room.lock() = Some(0);
    assert_eq!(r.device.prepare(&late), Err(Error::NoMemory));
    *r.watch.room.lock() = None;
    assert_eq!((r.device.prepare(&late), count()), (Ok(()), before + 5));
}

pub fn let_go(make: Make) {
    let r = Rig::new(make);
    let alive = || r.watch.codes.lock().iter().filter(|c| c.strong_count() > 0).count();
    let sweep = || _ = r.device.queue(opos_winabi::gpu::QUEUE_COPY).unwrap();
    sweep();
    let before = alive();
    // A pipeline still has what it was made of; its shader may be gone.
    let shader = shaders::store();
    let pipeline = r.device.compute(&ComputeDesc { shader: shader.clone() }).unwrap();
    assert_eq!(alive(), before + 1);
    drop((shader, pipeline));
    sweep();
    assert_eq!(alive(), before);
    // However many come and go, few are kept.
    for _ in 0..500 {
        r.device.prepare(&shaders::store()).unwrap();
        assert!(alive() <= 128);
    }
}
