//! Random scenes, changed again and again: each frame, of which only the
//! damage is drawn, is the CPU renderer's picture. On the software GPU, and
//! with the shaders run by the interpreter.

mod common;

use common::*;
use opos_gfx::{Content, Image, Rect, Scene};
use opos_gpu::Device;
use opos_render_gpu::Renderer;

/// `steps` random changes to a random scene of this size on `device`; how
/// many pixels were not the CPU's to the bit.
fn changes(device: Device, seed: u64, (width, height): (u32, u32), steps: u32) -> usize {
    let mut g = Random(seed * 7919 + 1);
    let mut scene = Scene::new(width, height, g.next() as u32);
    scene.set_blur_radius([5, 5, 1, 9][seed as usize % 4]);
    let (mut gpu, mut cpu) = (Renderer::new(device).unwrap(), Cpu::new(&scene));
    let (mut ids, mut differ) = (Vec::new(), 0);
    for step in 0..steps {
        (0..1 + g.below(3)).for_each(|_| g.change(&mut scene, &mut ids));
        let want = cpu.draw(&mut scene).to_vec();
        let (far, count) = apart(&frame(&mut gpu, &mut scene), &want);
        assert!(far <= NEAR, "seed {seed}, step {step}: {far} of 255 apart, {count} pixels differ");
        differ += count;
    }
    differ
}

#[test]
fn a_frame_of_the_damage_is_the_cpus_picture() {
    let differ = spread(12, |seed| changes(software(), seed, (160, 120), 40));
    println!("{differ} pixels of {} are not the CPU's to the bit", 12 * 40 * 160 * 120);
}

#[test]
fn the_interpreter_gives_the_cpus_picture_too() {
    let differ = spread(8, |seed| changes(plain::device().0, 200 + seed, (96, 72), if cfg!(debug_assertions) { 6 } else { 30 }));
    println!("{differ} pixels are not the CPU's to the bit");
}

/// The sum of `run` for each number below `count`, on four threads.
fn spread(count: u64, run: impl Fn(u64) -> usize + Sync) -> usize {
    let run = &run;
    std::thread::scope(|s| {
        let threads: Vec<_> = (0..4).map(|t| s.spawn(move || (t..count).step_by(4).map(run).sum::<usize>())).collect();
        threads.into_iter().map(|t| t.join().unwrap()).sum()
    })
}

#[test]
fn screens_of_odd_and_tiny_sizes() {
    for (i, size) in [(1, 1), (2, 3), (31, 17), (33, 64), (7, 129), (127, 5)].into_iter().enumerate() {
        changes(software(), 100 + i as u64, size, 25);
    }
}

#[test]
fn a_scene_that_changes_its_size() {
    let mut scene = Scene::new(90, 70, 0x20_4060);
    let id = scene.add(Rect::new(10, 10, 60, 40), Content::Image(Image::new(60, 40, 0x8040_2010)), 200, 8);
    scene.set_glass(id, Rect::new(0, 0, 60, 40));
    let mut gpu = Renderer::new(software()).unwrap();
    for (w, h) in [(90, 70), (131, 77), (64, 48), (90, 70)] {
        scene.resize(w, h);
        let want = Cpu::new(&scene).draw(&mut scene).to_vec();
        assert!(apart(&frame(&mut gpu, &mut scene), &want).0 <= NEAR, "{w}x{h}");
    }
}
