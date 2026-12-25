//! Pictures far larger than the screen, as any program can have them: they
//! look as the CPU draws them, cost no more than what shows of them, and one
//! that there is no memory for is missing without harm to the others.

mod common;

use common::*;
use opos_gfx::{Content, Frame, Image, Rect, Scene};
use opos_gpu::{Format, Memory};
use opos_render_gpu::Renderer;

/// A chain's picture whose rows are longer than a GPU has them: it cannot be
/// read where it lies.
fn chain(memory: &Memory, (width, height): (u32, u32), format: Format, serial: u64) -> Frame {
    let stride = width * 4 + 64;
    assert!(u64::from(stride) * u64::from(height) <= memory.size);
    Frame { base: memory.cpu.cast(), width, height, stride, format: format as u32, section: memory.handle, offset: 0, opaque: true, chain: 1, buffer: 0, serial }
}

/// Paints a part of a picture anew.
fn paint(g: &mut Random, f: &Frame, r: Rect) {
    let color = g.next() as u32;
    for (x, y) in (r.y0..r.y1).flat_map(|y| (r.x0..r.x1).map(move |x| (x as u32, y as u32))) {
        // SAFETY: inside the picture, and no frame is drawn now.
        unsafe { f.base.cast_mut().byte_add((y * f.stride + x * 4) as usize).write(color.wrapping_add((x / 3) << 9 ^ y / 2)) };
    }
}

/// A chain and an image, both far larger than the screen, that change, move,
/// and are scaled and cut.
#[test]
fn large_pictures_are_the_cpus() {
    const SIZE: (u32, u32) = (331, 257);
    let all = Rect::new(0, 0, SIZE.0 as i32, SIZE.1 as i32);
    for seed in 0..12 {
        let g = &mut Random(9000 + seed);
        let memory = software().memory(u64::from(SIZE.0 * 4 + 64) * u64::from(SIZE.1)).unwrap();
        let format = [Format::Bgra8Unorm, Format::Bgrx8Unorm, Format::Rgba8Unorm][seed as usize % 3];
        paint(g, &chain(&memory, SIZE, format, 0), all);
        let mut image = Image::new(SIZE.0, SIZE.1, 0x7020_3040);
        image.fill_rect(Rect::new(20, 20, 200, 150), 0xFF80_A0C0);
        let mut scene = Scene::new(100, 80, 0x0010_2030);
        let below = scene.add(all, Content::Image(image), 255, 5);
        let above = scene.add(all.offset(30, 20), Content::Frame(chain(&memory, SIZE, format, 0)), 255, 9);
        let (mut gpu, mut cpu) = (Renderer::new(software()).unwrap(), Cpu::new(&scene));
        for step in 1..60 {
            let id = g.pick(&[below, above]);
            match g.below(8) {
                0 => _ = scene.set_dest(id, None),
                1 => _ = scene.set_dest(id, Some(Rect::new(g.from(-30, 80), g.from(-30, 60), g.from(1, 90), g.from(1, 70)))),
                2 => _ = scene.set_dest(id, Some(Rect::new(g.from(-300, 50), g.from(-300, 50), g.from(300, 700), g.from(300, 700)))),
                // In its own size, but as a scaled one.
                3 => _ = scene.set_dest(id, Some(all.offset(g.from(-200, 80), g.from(-150, 60)))),
                4 => _ = scene.move_to(id, g.from(-250, 90), g.from(-200, 70)),
                5 => _ = scene.set_clip(id, Some((Rect::new(g.from(0, 50), g.from(0, 40), g.from(5, 60), g.from(5, 50)), g.below(9)))),
                6 => _ = scene.set_clip(id, None),
                _ => {}
            }
            let r = Rect::new(g.from(0, 300), g.from(0, 230), g.from(1, 90), g.from(1, 90)).intersect(&all);
            let f = chain(&memory, SIZE, format, step);
            paint(g, &f, r);
            scene.set_frame(above, f, &[r]);
            if g.below(2) == 0 {
                let color = g.color();
                scene.image_mut(below).unwrap().fill_rect(r, color);
                scene.damage_content(below, r);
            }
            let want = cpu.draw(&mut scene).to_vec();
            let (far, count) = apart(&frame(&mut gpu, &mut scene), &want);
            assert!(far <= NEAR, "seed {seed}, step {step}: {far} of 255 apart, {count} pixels differ");
        }
    }
}

/// The largest chain there is in a tiny window, scaled into it as the
/// compositor does or cut: no memory of the renderer's is larger than what a
/// screen needs.
#[test]
fn a_huge_chain_in_a_tiny_window_costs_little() {
    const SIDE: u32 = 16384;
    let (device, life) = plain::device();
    let memory = software().memory(u64::from(SIDE * 4 + 64) * u64::from(SIDE)).unwrap();
    let mut g = Random(5);
    let mut scene = Scene::new(160, 120, 0xFF10_2030);
    let place = Rect::new(20, 15, 10, 10);
    let id = scene.add(Rect::new(20, 15, SIDE as i32, SIDE as i32), Content::Frame(chain(&memory, (SIDE, SIDE), Format::Bgrx8Unorm, 0)), 255, 0);
    let (mut gpu, mut cpu) = (Renderer::new(device).unwrap(), Cpu::new(&scene));
    life.at_most(1 << 20);
    for (serial, dest) in [(1, Some(place)), (2, Some(place)), (3, None), (4, Some(place))] {
        let f = chain(&memory, (SIDE, SIDE), Format::Bgrx8Unorm, serial);
        paint(&mut g, &f, Rect::new(0, 0, 200, 150));
        paint(&mut g, &f, Rect::new(8000, 8000, 700, 900));
        scene.set_dest(id, dest);
        scene.set_frame(id, f, &[Rect::new(0, 0, SIDE as i32, SIDE as i32)]);
        let want = cpu.draw(&mut scene).to_vec();
        let (far, count) = apart(&frame(&mut gpu, &mut scene), &want);
        assert!(far <= NEAR, "picture {serial}: {far} of 255 apart, {count} pixels differ");
    }
}

/// A picture stretched over a window that a program put at the end of all
/// numbers shows nothing here too, and as far as may be it is drawn.
#[test]
fn a_picture_beyond_all_bounds_is_the_cpus() {
    const FAR: i32 = 1 << 20;
    let memory = software().memory(1 << 16).unwrap();
    let f = chain(&memory, (40, 30), Format::Bgrx8Unorm, 0);
    // (All of one colour: how a pixel is stretched over thousands is not
    // this test's.)
    // SAFETY: inside the picture, and no frame is drawn now.
    (0..30 * f.stride as usize / 4).for_each(|i| unsafe { f.base.cast_mut().add(i).write(0xFF80_4020) });
    let mut scene = Scene::new(100, 80, 0x0010_2030);
    let id = scene.add(Rect::new(0, 0, 40, 30), Content::Frame(f), 255, 0);
    let (mut gpu, mut cpu) = (Renderer::new(software()).unwrap(), Cpu::new(&scene));
    for [x0, y0, x1, y1] in [[i32::MIN + 50, 0, 100, 80], [10, 10, 90, 70], [0, 0, i32::MAX, 80], [i32::MIN, i32::MIN, i32::MAX, i32::MAX], [-FAR, -FAR, FAR, FAR], [0, i32::MIN + 1, 50, 40]] {
        scene.set_dest(id, Some(Rect::from_edges(x0, y0, x1, y1)));
        let want = cpu.draw(&mut scene).to_vec();
        let (far, count) = apart(&frame(&mut gpu, &mut scene), &want);
        assert!(far <= NEAR, "{x0}, {y0}, {x1}, {y1}: {far} of 255 apart, {count} pixels differ");
    }
}

/// Where memory ends, a new picture is black, or nothing if one can see
/// through it, and the rest is as ever; with memory it is there again.
#[test]
fn a_picture_without_memory_is_missing_alone() {
    let (device, life) = plain::device();
    let mut scene = Scene::new(200, 150, 0xFF10_2030);
    let small = Image::new(40, 30, 0xFF40_8020);
    scene.add(Rect::new(5, 5, 40, 30), Content::Image(small.clone()), 255, 4);
    let mut gpu = Renderer::new(device).unwrap();
    assert!(apart(&frame(&mut gpu, &mut scene), Cpu::new(&scene).draw(&mut scene)).0 <= NEAR);
    life.at_most(64 << 10);
    let mut large = Image::new(190, 140, 0xFF60_2090);
    for (opaque, instead) in [(true, 0xFF00_0000), (false, 0)] {
        large.opaque = opaque;
        let id = scene.add(Rect::new(3, 3, 190, 140), Content::Image(large.clone()), 255, 7);
        let over = scene.add(Rect::new(60, 60, 40, 30), Content::Image(small.clone()), 200, 0);
        let got = frame(&mut gpu, &mut scene);
        scene.set_content(id, Content::Solid(instead));
        let want = Cpu::new(&scene).draw(&mut scene).to_vec();
        assert!(apart(&got, &want).0 <= NEAR, "opaque {opaque}: more is wrong than the picture");
        scene.set_content(id, Content::Image(large.clone()));
        life.at_most(u64::MAX);
        let want = Cpu::new(&scene).draw(&mut scene).to_vec();
        assert!(apart(&frame(&mut gpu, &mut scene), &want).0 <= NEAR, "opaque {opaque}: it is not there again");
        life.at_most(64 << 10);
        scene.remove(id);
        scene.remove(over);
        frame(&mut gpu, &mut scene);
    }
}
