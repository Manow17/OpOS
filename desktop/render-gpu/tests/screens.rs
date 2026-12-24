//! What a frame comes from and goes to: windows' chains, screens that are
//! still shown, and a device that is lost in the middle of a frame.

mod common;

use common::*;
use opos_gfx::{Content, Frame, Rect, Scene};
use opos_gpu::{Device, Error, Format, Texture, usage};
use opos_render_gpu::Renderer;
use std::time::Duration;

/// A texture's pixels as they are now.
fn pixels(t: &Texture) -> Vec<u32> {
    let (w, h, row) = (t.desc.width as usize, t.desc.height as usize, t.layout.mips[0].row as usize);
    // SAFETY: the texture's rows, which are mapped.
    let row = |y: usize| unsafe { std::slice::from_raw_parts(t.memory.cpu.add(t.offset as usize + y * row).cast::<u32>(), w) };
    (0..h).flat_map(|y| row(y).to_vec()).collect()
}

/// Frames of a chain of three pictures, in every format, with rows as the
/// GPU has them (read where they lie) and longer ones (copied).
#[test]
fn windows_chains_are_the_cpus_pictures() {
    for (i, format) in [Format::Bgra8Unorm, Format::Bgrx8Unorm, Format::Rgba8Unorm].into_iter().enumerate() {
        for (opaque, longer) in [(false, 0), (true, 0), (false, 64), (true, 64)] {
            // (At full opacity an opaque one is copied.)
            for clip in [None, Some((Rect::new(24, 10, 50, 44), 7))] {
                [230, 255].into_iter().for_each(|opacity| chain(&mut Random(77 + i as u64), format, opaque, opacity, longer, clip));
            }
        }
    }
}

fn chain(g: &mut Random, format: Format, opaque: bool, opacity: u8, longer: u32, clip: Option<(Rect, u32)>) {
    let (w, h) = (61_u32, 43_u32);
    let device = software();
    let desc = opos_gpu::TextureDesc { dimension: opos_gpu::Dimension::D2, format, width: w, height: h, depth: 1, layers: 1, mips: 1, samples: 1, usage: usage::SAMPLED | usage::SCREEN };
    let stride = device.layout(&desc).unwrap().mips[0].row + longer;
    let memory: Vec<_> = (0..3).map(|_| software().memory(u64::from(stride * h) + 4096).unwrap()).collect();
    let frame_of = |serial: u64| {
        let m = &memory[serial as usize % 3];
        let base = m.cpu.wrapping_add(4096).cast::<u32>().cast_const();
        Frame { base, width: w, height: h, stride, format: format as u32, section: m.handle, offset: 4096, opaque, chain: 9, buffer: serial as u32 % 3, serial }
    };
    let paint = |f: &Frame, r: Rect, color: u32| {
        for y in r.y0..r.y1 {
            for x in r.x0..r.x1 {
                // SAFETY: inside the picture, and no frame is drawn now.
                unsafe { f.base.cast_mut().byte_add((y as u32 * stride + x as u32 * 4) as usize).write(color.wrapping_add(x as u32 / 4)) };
            }
        }
    };
    let whole = Rect::new(0, 0, w as i32, h as i32);
    (0..3).for_each(|s| paint(&frame_of(s), whole, 0x6020_3040));
    let mut scene = Scene::new(100, 80, 0x0010_2030);
    let id = scene.add(Rect::new(20, 15, 70, 50), Content::Frame(frame_of(0)), opacity, 9);
    scene.set_clip(id, clip);
    let (mut gpu, mut cpu) = (Renderer::new(device).unwrap(), Cpu::new(&scene));
    for serial in 1..12 {
        let r = Rect::new(g.from(0, 40), g.from(0, 30), g.from(1, 20), g.from(1, 12));
        // Every picture of the chain has all that changed until now.
        let color = opos_gfx::pixel::premultiply(g.next() as u32 & !7);
        (0..3).for_each(|s| paint(&frame_of(s), r, color));
        scene.set_frame(id, frame_of(serial), &[r]);
        let want = cpu.draw(&mut scene).to_vec();
        let far = apart(&frame(&mut gpu, &mut scene), &want).0;
        assert!(far <= NEAR, "{format:?}, opaque {opaque}, opacity {opacity}, rows {stride}, clip {clip:?}, picture {serial}: {far} apart");
    }
    // Another picture that nobody spoke of is seen only where it lies.
    (0..3).for_each(|s| paint(&frame_of(s), whole, 0xF0C0_D0E0));
    scene.damage_all();
    let want = cpu.draw(&mut scene).to_vec();
    let same = apart(&frame(&mut gpu, &mut scene), &want).0 <= NEAR;
    assert_eq!(same, longer == 0, "{format:?}, rows {stride}, clip {clip:?}: whether it is read where it lies");
}

#[test]
fn a_picture_that_shows_is_not_drawn_into() {
    let mut g = Random(4242);
    let mut scene = Scene::new(80, 60, 0xFF_8040);
    let mut gpu = Renderer::new(software()).unwrap();
    let (mut shown, mut ids) = (Vec::new(), Vec::new());
    for _ in 0..3 {
        g.change(&mut scene, &mut ids);
        scene.damage_all();
        let d = gpu.frame(&mut scene).unwrap().unwrap();
        shown.push((d.picture.clone(), pixels(d.picture), d.gone.1));
    }
    scene.damage_all();
    let want = Cpu::new(&scene).draw(&mut scene).to_vec();
    // The screen lets go of the first while the fourth waits for one.
    let gone = gpu.gone().handle();
    std::thread::scope(|s| {
        s.spawn(|| {
            std::thread::sleep(Duration::from_millis(100));
            assert!(shown.iter().all(|(t, was, _)| pixels(t) == *was), "a picture that shows was drawn into");
            opos_gpu::host::system().signal(opos_gpu::backend::Point { fence: gone, value: shown[0].2 }).unwrap();
        });
        let d = gpu.frame(&mut scene).unwrap().unwrap();
        assert_eq!(d.picture.memory.handle, shown[0].0.memory.handle, "the one let go is used again");
        assert!(apart(&pixels(d.picture), &want).0 <= NEAR);
    });
    assert!(shown[1..].iter().all(|(t, was, _)| pixels(t) == *was), "a picture that shows was drawn into");
    // Nothing is let go: an error in the end, not a picture spoilt.
    scene.damage_all();
    assert!(gpu.frame(&mut scene).is_err());
}

/// The device ends after `draws` more, somewhere in a random scene's frames.
fn lost_after(draws: u32) {
    let (device, life): (Device, _) = plain::device();
    let mut g = Random(99 + u64::from(draws % 5));
    let mut scene = Scene::new(48, 36, 0xFF20_4060);
    let (mut gpu, mut ids) = (Renderer::new(device).unwrap(), Vec::new());
    (0..5).for_each(|_| ids.push(g.layer(&mut scene)));
    let mut shows: Option<(Texture, Vec<u32>, u64)> = None;
    life.ends_after(draws);
    loop {
        g.change(&mut scene, &mut ids);
        let want = Cpu::new(&scene).draw(&mut scene).to_vec();
        let next = match gpu.frame(&mut scene) {
            Ok(None) => continue,
            Ok(Some(d)) => (d.picture.clone(), pixels(d.picture), d.gone.1),
            Err(e) => {
                assert!(matches!(e, Error::Lost) && life.over(), "{e:?}");
                break;
            }
        };
        assert!(!life.over(), "a picture given out by a lost device");
        assert!(apart(&next.1, &want).0 <= NEAR, "a wrong picture");
        if let Some((_, _, gone)) = shows.replace(next) {
            gpu.gone().signal(gone).unwrap();
        }
    }
    if let Some((t, was, _)) = &shows {
        assert!(pixels(t) == *was, "what shows was drawn into while the device was lost");
    }
    scene.damage_all();
    assert!(gpu.frame(&mut scene).is_err(), "a lost device draws again");
}

#[test]
fn a_lost_device_gives_no_picture() {
    (0..40).for_each(lost_after);
}
