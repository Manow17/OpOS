//! Heaps that are only memory, whose entries the program packs itself.

use super::Make;
use super::rig::*;
use crate::{Checks, Hold};
use opos_gputypes::backend::Purpose;
use opos_gputypes::*;
use opos_winabi::gpu::QUEUE_COMPUTE;

pub fn plain(make: Make) {
    let r = &Rig::new(make);
    let views = r.device.plain_heap(Purpose::Views, 100 * VIEW_BYTES as u64).unwrap();
    let samplers = r.device.plain_heap(Purpose::Samplers, 100 * SAMPLER_BYTES as u64).unwrap();
    // The size is whole pages, and all of them count.
    assert_eq!((views.size, samplers.size), (8192, 4096));
    let last = views.size as u32 / VIEW_BYTES as u32 - 1;
    let dispatch = |hold, heaps: [u64; 2], slot| {
        let mut l = r.device.list_with(QUEUE_COMPUTE, hold, Checks::Full);
        l.push(Command::Pipeline(r.dispatch.clone()));
        l.push(Command::Heaps { views: heaps[0], samplers: heaps[1] });
        l.root(true, 2, &[slot]);
        l.push(Command::Dispatch { groups: [1; 3] });
        l.finish().map(|_| ())
    };
    let both = [views.address, samplers.address];
    assert_eq!(dispatch(Hold::Nothing, both, 0), Ok(()));
    assert_eq!(dispatch(Hold::Nothing, both, last), Ok(()));
    assert_eq!(dispatch(Hold::Nothing, both, last + 1), Err(Error::Invalid("a shader reads past its heap")));
    assert_eq!(dispatch(Hold::Everything, both, 0), Err(Error::Invalid("a plain heap in a list that holds what it uses")));
    const NONE: Error = Error::Invalid("an address that is no heap's");
    assert_eq!(dispatch(Hold::Nothing, [both[1], 0], 0), Err(NONE));
    assert_eq!(dispatch(Hold::Nothing, [both[0] + 64, 0], 0), Err(NONE));
    // An entry has the bytes that a heap of the layer's gets.
    let desc = texture_view(&r.picture, Format::Rgba8Srgb);
    let (view, sampler) = (r.device.pack_view(&desc).unwrap(), r.device.pack_sampler(&SAMPLER).unwrap());
    // SAFETY: slots 1 of both, which nobody else uses.
    unsafe {
        views.cpu.add(VIEW_BYTES).cast::<[u8; VIEW_BYTES]>().write(view);
        samplers.cpu.add(SAMPLER_BYTES).cast::<[u8; SAMPLER_BYTES]>().write(sampler);
        let there = r.device.inner.core.find(r.views.address(), 1).map(|(m, _)| m.cpu.add(VIEW_BYTES).cast::<[u8; VIEW_BYTES]>().read());
        assert_eq!(there, Some(view));
    }
    // The rules for descriptions are the same, and only the program writes.
    let wrong = ViewDesc::Buffer { buffer: r.cut(65532, 8), stride: 0, format: Format::Unknown, write: false, counter: None };
    assert_eq!(r.device.pack_view(&wrong), Err(Error::Invalid("a buffer outside its memory")));
    assert_eq!(r.device.pack_sampler(&SamplerDesc { anisotropy: 0, ..SAMPLER }), Err(Error::Invalid("anisotropy of 1 to 16")));
    let whole = Buffer { size: views.size, offset: 0, memory: views };
    assert_eq!(r.one(Command::FillBuffer { to: whole.clone(), value: 0 }).err(), Some(Error::Invalid("a write into memory that is only read")));
    // Its address is a heap's only while it lives.
    drop(whole);
    assert_eq!(dispatch(Hold::Nothing, both, 0), Err(NONE));
}
