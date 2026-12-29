//! Chains over the software GPU and a screen nobody sees.

use super::*;
use crate::colors::POINTS;
use crate::latency::Waitable;
use crate::testing::{Device, Drawing};
use crate::{Settings, default_adapter};
use opos_gpu::Fence;
use std::vec::Vec;

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn WaitForSingleObject(handle: usize, ms: u32) -> u32;
    fn CloseHandle(handle: usize) -> i32;
}

#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CreateWindowExW(more: u32, class: *const u16, name: *const u16, style: u32, x: i32, y: i32, w: i32, h: i32, parent: usize, menu: usize, module: usize, with: usize) -> usize;
    fn DestroyWindow(window: usize) -> i32;
}

/// A window that is never shown. (Without one a present goes nowhere, and
/// that is a success.)
struct Hidden(usize);

impl Hidden {
    fn new() -> Hidden {
        const WS_POPUP: u32 = 0x8000_0000;
        let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
        // SAFETY: a class of the system's, and no more pointers.
        let window = unsafe { CreateWindowExW(0, class.as_ptr(), class.as_ptr(), WS_POPUP, 0, 0, 24, 9, 0, 0, 0, 0) };
        assert_ne!(window, 0);
        Hidden(window)
    }
}

impl Drop for Hidden {
    fn drop(&mut self) {
        // SAFETY: this thread's.
        unsafe { DestroyWindow(self.0) };
    }
}

const DISCARD: Model = Model::Discard;
const SEQUENTIAL: Model = Model::Sequential;
const FLIP_SEQUENTIAL: Model = Model::FlipSequential;
const FLIP_DISCARD: Model = Model::FlipDiscard;

fn device(queue: bool) -> Arc<Drawing> {
    Device::new(default_adapter(true).unwrap(), queue).unwrap().draws().clone()
}

fn desc(model: Model, buffers: u32) -> ChainDesc {
    ChainDesc { width: 24, height: 9, format: Format::Rgba8Unorm, number: 28, buffers, samples: 1, usage: DXGI_USAGE_RENDER_TARGET_OUTPUT, flags: 0, model }
}

fn chain(draws: &Arc<Drawing>, desc: &ChainDesc) -> Pictures {
    static WINDOWS: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(0x1_0000_0001);
    let window = WINDOWS.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
    Pictures::new(draws.clone(), Pace::Device(Arc::default()), window, desc).unwrap()
}

/// A picture of the kernel's chain.
fn on_screen(chain: &Pictures, at: u32) -> &Texture {
    chain.made.chain.as_ref().unwrap().texture(at)
}

/// Frame `n` is `n` in every channel.
fn draw(draws: &Drawing, chain: &Pictures, frame: u32) {
    let at = chain.index() as usize;
    assert_eq!(draws.clear(chain.made.texture(at), [frame as f32 / 255.0; 4]), S_OK);
}

fn frame_in(draws: &Drawing, texture: &Texture) -> u32 {
    let texel = draws.read(texture).unwrap();
    assert_eq!(texel, texel & 255 | (texel & 255) << 8 | (texel & 255) << 16 | (texel & 255) << 24, "one channel is off");
    texel & 255
}

/// Which frame each buffer has after five: measured with WARP.
#[test]
fn buffers_go_round() {
    let cases: [(Model, u32, &[u32]); 8] = [
        (DISCARD, 1, &[5]),
        (DISCARD, 3, &[5]),
        (SEQUENTIAL, 1, &[5]),
        (SEQUENTIAL, 2, &[4, 5]),
        (FLIP_SEQUENTIAL, 3, &[3, 4, 5]),
        (FLIP_DISCARD, 3, &[3]),
        (FLIP_SEQUENTIAL, 5, &[1, 2, 3, 4, 5]), // more than the kernel's chain has
        (FLIP_DISCARD, 2, &[4]),
    ];
    let draws = device(false);
    for (model, buffers, wanted) in cases {
        let mut chain = chain(&draws, &desc(model, buffers));
        for frame in 1..=5 {
            draw(&draws, &chain, frame);
            let shown = chain.made.picture;
            assert_eq!(chain.present(0, 0, &[]), S_OK);
            assert_eq!(frame_in(&draws, on_screen(&chain, shown)), frame, "{model:?} x{buffers}: what the screen got");
        }
        let seen: Vec<u32> = (0..wanted.len()).map(|i| frame_in(&draws, chain.made.texture(i))).collect();
        assert_eq!((seen.as_slice(), chain.count(), chain.index()), (wanted, 5, 0), "{model:?} x{buffers}");
        // Only the kinds that keep buffers show more than one.
        assert_eq!(chain.buffer(1).is_ok(), buffers > 1 && !model.hides(), "{model:?} x{buffers}");
        assert_eq!(chain.buffer(buffers).err(), Some(DXGI_ERROR_INVALID_CALL));
    }
}

#[test]
fn direct3d_12s_buffers_keep_their_pictures() {
    let draws = device(true);
    for buffers in [3, 6] {
        let mut chain = chain(&draws, &desc(FLIP_DISCARD, buffers));
        for frame in 0..buffers + 2 {
            assert_eq!(chain.index(), frame % buffers);
            assert!(chain.buffer(buffers - 1).is_ok());
            draw(&draws, &chain, frame + 1);
            assert_eq!(chain.present(0, 0, &[]), S_OK);
        }
        let seen: Vec<u32> = (0..buffers as usize).map(|i| frame_in(&draws, chain.made.texture(i))).collect();
        assert_eq!(seen[..3], [buffers + 1, buffers + 2, 3]);
    }
}

#[test]
fn samples_are_resolved_and_srgb_goes_as_it_is() {
    let draws = device(false);
    for (format, samples, wanted) in [(Format::Rgba8Unorm, 4, 0x80), (Format::Bgra8Srgb, 1, 0xBC), (Format::Rgba8Srgb, 4, 0xBC)] {
        let mut chain = chain(&draws, &ChainDesc { format, samples, ..desc(DISCARD, 1) });
        let shown = chain.made.picture;
        assert_eq!(draws.clear(chain.made.texture(0), [0.501; 4]), S_OK);
        assert_eq!(chain.present(1, 0, &[]), S_OK);
        assert_eq!(draws.read(on_screen(&chain, shown)).unwrap() & 255, wanted, "{format:?} x{samples}");
    }
}

#[test]
fn a_present_again_keeps_the_buffer() {
    let draws = device(false);
    for model in [DISCARD, SEQUENTIAL, FLIP_SEQUENTIAL] {
        let mut chain = chain(&draws, &desc(model, 2));
        let before = if model.flips() { DXGI_ERROR_INVALID_CALL } else { S_OK };
        assert_eq!(chain.present(0, DXGI_PRESENT_DO_NOT_SEQUENCE, &[]), before, "{model:?}");
        chain.count = 0;
        draw(&draws, &chain, 1);
        assert_eq!((chain.present(0, 0, &[]), chain.count()), (S_OK, 1));
        draw(&draws, &chain, 2);
        assert_eq!((chain.present(1, DXGI_PRESENT_DO_NOT_SEQUENCE, &[]), chain.present(1, DXGI_PRESENT_TEST, &[]), chain.count()), (S_OK, S_OK, 2));
        assert_eq!(frame_in(&draws, chain.made.texture(0)), 2, "{model:?}: the same buffer still");
    }
}

/// What the screen gets of a level that every channel has.
fn level_shown(draws: &Drawing, chain: &mut Pictures, level: f32) -> u32 {
    assert_eq!(draws.clear(chain.made.texture(0), [level; 4]), S_OK);
    assert_eq!(chain.present(1, 0, &[]), S_OK);
    let shown = (chain.made.picture + COPIED - 1) % COPIED;
    draws.read(on_screen(&chain, shown)).unwrap() & 255
}

/// Format 89: 384 of 1023 is black and 894 white.
#[test]
fn ten_wide_bits_come_to_eight() {
    let draws = device(false);
    let wide = ChainDesc { format: Format::Rgb10a2Unorm, number: DXGI_FORMAT_R10G10B10_XR_BIAS_A2_UNORM, ..desc(DISCARD, 1) };
    let mut chain = chain(&draws, &wide);
    for (number, wanted) in [(0, 0), (384, 0), (639, 128), (894, 255), (1023, 255)] {
        assert_eq!(level_shown(&draws, &mut chain, number as f32 / 1023.0), wanted, "{number}");
    }
    // And as any other after a change of the format.
    assert_eq!(chain.resize(&desc(DISCARD, 1)), S_OK);
    assert_eq!(level_shown(&draws, &mut chain, 0.2), 51);
}

/// Of every kind and number of buffers, whose contents a ramp must not change.
#[test]
fn ramps_change_only_what_the_screen_gets() {
    let draws = device(false);
    let half = || Some(Arc::new(core::array::from_fn::<_, POINTS, _>(|n| DXGI_RGB { Red: n as f32 / 2048.0, Green: n as f32 / 2048.0, Blue: n as f32 / 2048.0 })));
    for (model, buffers, number) in [(DISCARD, 1, 28), (SEQUENTIAL, 2, 28), (FLIP_SEQUENTIAL, 3, 28), (FLIP_DISCARD, 4, 28), (DISCARD, 1, 29)] {
        let format = opos_d3d_common::format(number).unwrap();
        let mut chain = chain(&draws, &ChainDesc { format, number, ..desc(model, buffers) });
        assert_eq!((chain.present(1, 0, &[]), chain.ramp(half())), (S_OK, Ok(())));
        assert!(chain.presented());
        let before = chain.made.first;
        let shown = level_shown(&draws, &mut chain, 200.0 / 255.0);
        // (sRGB's own curve makes 229 of 200.)
        assert_eq!(shown, if number == 28 { 100 } else { 114 }, "{model:?} x{buffers} {number}");
        let kept = if chain.made.own.len() == 1 { 0 } else { before };
        assert_eq!(draws.read(&chain.made.own[kept]).unwrap() & 255, if number == 28 { 200 } else { 229 }, "{model:?}: the program's own");
        assert_eq!(chain.ramp(None), Ok(()));
        assert_eq!(level_shown(&draws, &mut chain, 0.2), if number == 28 { 51 } else { 124 }, "{model:?}: without it again");
        assert_eq!((chain.count(), chain.index()), (3, 0));
    }
}

/// Drawing whose end comes when the test says so.
struct Late(Arc<Drawing>, Fence);

impl Draws for Late {
    fn gpu(&self) -> &Arc<opos_d3d_common::Gpu> {
        self.0.gpu()
    }
    fn buffers(&self, textures: &[Texture], desc: &ChainDesc) -> Result<Vec<Box<dyn BackBuffer>>, i32> {
        self.0.buffers(textures, desc)
    }
    fn finish(&self, last: &mut dyn FnMut(&mut List)) -> Result<(Fence, u64), i32> {
        self.0.finish(last)?;
        Ok((self.1.clone(), 1))
    }
    fn removed(&self) -> i32 {
        S_OK
    }
}

fn late() -> (Arc<Late>, Fence) {
    let draws = device(false);
    let done = draws.gpu().device.fence(0).unwrap();
    (Arc::new(Late(draws, done.clone())), done)
}

#[test]
fn as_many_presents_wait_as_the_latency_allows() {
    let (draws, done) = late();
    let settings = Arc::new(Settings::default());
    let mut chain = Pictures::new(draws, Pace::Device(settings.clone()), 0x2_0000_0001, &desc(FLIP_DISCARD, 4)).unwrap();
    let mut try_one = || chain.present(1, DXGI_PRESENT_DO_NOT_WAIT, &[]);
    assert_eq!([try_one(), try_one(), try_one(), try_one()], [S_OK, S_OK, S_OK, DXGI_ERROR_WAS_STILL_DRAWING]);
    done.signal(1).unwrap();
    assert_eq!((chain.present(1, 0, &[]), chain.count()), (S_OK, 4));
}

#[test]
fn the_waitable_object_counts_pictures_on_the_screen() {
    let (draws, done) = late();
    let waitable = Waitable::new().unwrap();
    let handle = waitable.handle();
    // SAFETY: our own handle.
    let there = |ms| unsafe { WaitForSingleObject(handle, ms) } == 0;
    let mut chain = Pictures::new(draws, Pace::Own(waitable), 0x3_0000_0001, &desc(FLIP_DISCARD, 3)).unwrap();
    assert!(there(0) && !there(0), "one at first");
    assert_eq!(chain.present(1, 0, &[]), S_OK);
    assert!(!there(50), "nothing is drawn yet");
    done.signal(1).unwrap();
    assert!(there(5000));
    // Each one gives one, and no more.
    for _ in 0..5 {
        assert_eq!(chain.present(1, 0, &[]), S_OK);
        assert!(there(5000));
    }
    assert!(!there(50));
    // More at once, and fewer take nothing back.
    let waitable = chain.pace().waitable().unwrap();
    assert_eq!((waitable.set(3), waitable.set(1), waitable.set(0)), (S_OK, S_OK, DXGI_ERROR_INVALID_CALL));
    assert!(there(0) && there(0) && !there(0));
    // What was on its way when the size changed is given back.
    assert_eq!((chain.present(1, 0, &[]), chain.resize(&desc(FLIP_DISCARD, 2))), (S_OK, S_OK));
    assert!(there(0) && !there(50));
    drop(chain);
    // SAFETY: as above.
    assert_eq!(unsafe { CloseHandle(handle) }, 1);
}

#[test]
fn another_size_starts_anew() {
    let draws = device(false);
    for model in [DISCARD, SEQUENTIAL, FLIP_SEQUENTIAL] {
        let mut chain = chain(&draws, &desc(model, 2));
        draw(&draws, &chain, 1);
        assert_eq!(chain.present(1, 0, &[[0, 0, 4, 4]]), S_OK);
        assert_eq!(chain.resize(&ChainDesc { width: 7, height: 30, ..desc(model, 3) }), S_OK);
        assert_eq!((chain.presented(), chain.count(), chain.held()), (false, 1, false));
        assert_eq!(frame_in(&draws, chain.made.texture(0)), 0);
        assert_eq!((chain.present(1, 0, &[]), chain.count()), (S_OK, 2));
        assert_eq!(chain.shown().err(), Some(DXGI_ERROR_UNSUPPORTED)); // until piece 23
    }
}

/// Two presents, until the first is on the screen: then no other chain has the
/// window, and a chain that lost it before has a new one of the kernel's.
fn take_window(chain: &mut Pictures) {
    assert_eq!((chain.present(1, 0, &[]), chain.present(1, 0, &[])), (S_OK, S_OK));
    assert!(chain.made.chain.as_ref().unwrap().released().wait(1, 50_000_000).unwrap());
    assert_eq!(chain.made.presents, 2);
}

/// Two of the older kind on one window: each gets it back with its present.
#[test]
fn chains_take_turns_at_a_window() {
    let draws = device(false);
    let window = Hidden::new();
    let new = || Pictures::new(draws.clone(), Pace::Device(Arc::default()), window.0, &desc(DISCARD, 1)).unwrap();
    let mut two = [new(), new()];
    for n in 0..6 {
        let chain = &mut two[n % 2];
        draw(&draws, chain, n as u32);
        take_window(chain);
        assert_eq!(frame_in(&draws, on_screen(&chain, 0)), n as u32);
    }
    assert_eq!((two[0].count(), two[1].count()), (6, 6));
}

/// An older kind may come to a flip's window. The flip takes it back, and who
/// waits for its object gets one for each present all the same.
#[test]
fn a_flip_takes_its_window_back() {
    let draws = device(false);
    for buffers in [5, 3] {
        let window = Hidden::new();
        let waitable = Waitable::new().unwrap();
        let handle = waitable.handle();
        // SAFETY: our own handle.
        let there = |ms| unsafe { WaitForSingleObject(handle, ms) } == 0;
        let mut flip = Pictures::new(draws.clone(), Pace::Own(waitable), window.0, &desc(FLIP_SEQUENTIAL, buffers)).unwrap();
        let mut other = Pictures::new(draws.clone(), Pace::Device(Arc::default()), window.0, &desc(DISCARD, 1)).unwrap();
        assert!(there(0));
        let mut frame = 0;
        for round in 0..3 {
            // More of them in the first round than ever again.
            for n in 0..6 - 2 * round {
                frame += 1;
                draw(&draws, &flip, frame);
                assert_eq!(flip.present(1, 0, &[]), S_OK, "x{buffers}, round {round}, present {n}");
                assert!(there(5000), "x{buffers}, round {round}, present {n}");
            }
            assert!(!there(50), "x{buffers}, round {round}: one too many");
            take_window(&mut other);
        }
        // Its buffers went round as if nothing had been.
        let last = buffers as usize - 1;
        assert_eq!((flip.count(), frame_in(&draws, flip.made.texture(last))), (frame, frame));
        // SAFETY: as above.
        assert_eq!(unsafe { CloseHandle(handle) }, 1);
    }
}

/// Buffers that no device makes.
struct Never(Arc<Drawing>);

impl Draws for Never {
    fn gpu(&self) -> &Arc<opos_d3d_common::Gpu> {
        self.0.gpu()
    }
    fn buffers(&self, _: &[Texture], _: &ChainDesc) -> Result<Vec<Box<dyn BackBuffer>>, i32> {
        Err(DXGI_ERROR_UNSUPPORTED)
    }
    fn finish(&self, _: &mut dyn FnMut(&mut List)) -> Result<(Fence, u64), i32> {
        Err(DXGI_ERROR_UNSUPPORTED)
    }
    fn removed(&self) -> i32 {
        S_OK
    }
}

#[test]
fn a_size_that_fails_changes_nothing() {
    let draws = device(true);
    let mut chain = chain(&draws, &desc(FLIP_DISCARD, 3));
    assert_eq!(chain.present(1, 0, &[]), S_OK);
    assert_eq!(chain.resize_with(Arc::new(Never(draws.clone())), &desc(FLIP_DISCARD, 2)), DXGI_ERROR_UNSUPPORTED);
    draw(&draws, &chain, 9);
    assert_eq!((chain.index(), chain.desc.buffers, chain.present(1, 0, &[]), chain.count()), (1, 3, S_OK, 2));
}

#[test]
fn a_chain_outlives_its_window() {
    let draws = device(false);
    for (model, buffers) in [(DISCARD, 1), (SEQUENTIAL, 2), (FLIP_SEQUENTIAL, 3), (FLIP_DISCARD, 2)] {
        // Sized after its window went: the kernel has no chain for it.
        let mut chain = Pictures::new(draws.clone(), Pace::Device(Arc::default()), 0, &desc(model, buffers)).unwrap();
        assert!(chain.made.chain.is_none());
        for frame in 1..=6 {
            draw(&draws, &chain, frame);
            assert_eq!(chain.present(1, 0, &[]), S_OK, "{model:?}");
            assert_eq!(frame_in(&draws, chain.made.texture(0)), frame);
        }
        assert_eq!((chain.count(), chain.shown().unwrap()), (6, Shown::default()));
        assert_eq!(chain.resize(&ChainDesc { width: 5, ..desc(model, buffers) }), S_OK);
        assert_eq!(chain.present(0, 0, &[]), S_OK);
    }
}
