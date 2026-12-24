//! The scenes of the desktop's 127 reference pictures, as `scenes.txt` has
//! them, with pixels made up here: their lists pass the graphics layer's
//! checks over a back end that draws nothing, and the software GPU draws
//! what the CPU does.
//!
//! `scenes.txt` was written by the compositor in its test (`opcomp test`),
//! at each `OPOS-GUI-SHOT`: a line for the scene (name, size, background and
//! blur radius), then one for each layer that shows, from the bottom up:
//! `rect opacity radius glass dest opaque content`, where rectangles are
//! `x0,y0,x1,y1` or `-`. The pictures themselves are compared in OpOS
//! (`xtask/src/gpu/renderer.rs`).

mod common;

use common::*;
use opos_gfx::shadow::Shadow;
use opos_gfx::{Content, Image, Rect, Scene};
use opos_render_gpu::Renderer;

/// The scenes in the file, by their first lines.
fn desktops() -> Vec<(&'static str, Vec<&'static str>)> {
    let mut all: Vec<(&str, Vec<&str>)> = Vec::new();
    for line in include_str!("scenes.txt").lines() {
        match (line.strip_prefix(' '), all.last_mut()) {
            (Some(layer), Some(scene)) => scene.1.push(layer),
            _ => all.push((line, Vec::new())),
        }
    }
    all
}

fn number<T: std::str::FromStr>(word: &str) -> T {
    word.parse().unwrap_or_else(|_| panic!("a number: {word:?}"))
}

fn rect(word: &str) -> Option<Rect> {
    let mut n = word.split(',').map(|n| n.parse().ok());
    Some(Rect::from_edges(n.next()??, n.next()??, n.next()??, n.next()??))
}

fn hex(word: &str) -> u32 {
    u32::from_str_radix(word, 16).unwrap()
}

/// Made-up pixels: bands of colour, and noise in between.
fn picture(g: &mut Random, width: u32, height: u32, opaque: bool) -> Image {
    let (colors, mut image) = ([g.color(), g.color(), g.color()], Image::new(width, height, 0));
    for (i, p) in image.pixels.iter_mut().enumerate() {
        let (x, y) = (i as u32 % width, i as u32 / width);
        let c = if y % 16 < 3 { opos_gfx::pixel::premultiply(g.next() as u32) } else { colors[((x / 7 + y / 16) % 3) as usize] };
        *p = if opaque { c | 0xFF00_0000 } else { c };
    }
    image.opaque = opaque;
    image
}

fn content(g: &mut Random, words: &[&str]) -> Content {
    match words {
        ["solid", color] => Content::Solid(hex(color)),
        ["image", width, height, opaque] => Content::Image(picture(g, number(width), number(height), *opaque == "1")),
        ["shadow", shape, radius, blur, alpha, hole, hole_radius] => Content::Shadow(Shadow {
            shape: rect(shape).unwrap(),
            radius: number(radius),
            blur: number(blur),
            alpha: number(alpha),
            hole: rect(hole).unwrap_or(Rect::EMPTY),
            hole_radius: number(hole_radius),
        }),
        _ => panic!("a content: {words:?}"),
    }
}

/// The scene of these lines, and its name.
fn build((head, layers): &(&'static str, Vec<&str>)) -> (&'static str, Scene) {
    let words: Vec<&str> = head.split(' ').collect();
    let [name, width, height, background, blur] = words[..] else { panic!("a scene: {head:?}") };
    let mut scene = Scene::new(number(width), number(height), hex(background));
    scene.set_blur_radius(number(blur));
    let mut g = Random(name.bytes().fold(1, |n: u64, b| n.wrapping_mul(31).wrapping_add(b.into())));
    for layer in layers {
        let words: Vec<&str> = layer.split(' ').collect();
        let mut content = content(&mut g, &words[6..]);
        // What the scene calls opaque has to be.
        if let (Some(opaque), Content::Image(i)) = (rect(words[5]), &mut content) {
            let width = i.width as i32;
            i.pixels.iter_mut().zip(0..).filter(|(_, n)| opaque.contains_point(n % width, n / width)).for_each(|(p, _)| *p |= 0xFF00_0000);
        }
        let id = scene.add(rect(words[0]).unwrap(), content, number(words[1]), number(words[2]));
        scene.set_glass(id, rect(words[3]).unwrap_or(Rect::EMPTY));
        scene.set_dest(id, rect(words[4]));
        scene.set_opaque(id, rect(words[5]));
    }
    (name, scene)
}

/// (A picture made later needs none.)
#[test]
fn they_are_those_of_the_127_pictures() {
    let mut names: Vec<&str> = desktops().iter().map(|(head, _)| head.split(' ').next().unwrap()).collect();
    names.iter().for_each(|n| assert!(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../tests/golden/{n}.png")).exists(), "{n} is no picture"));
    names.sort();
    names.dedup();
    assert_eq!(names.len(), 127);
}

#[test]
fn their_lists_pass_the_layers_checks() {
    let mut r = Renderer::new(opos_gpu::host::null_device()).unwrap();
    for lines in &desktops() {
        let (name, mut scene) = build(lines);
        // Whole, and a part of it.
        for part in [scene.bounds(), Rect::new(200, 150, 300, 250)] {
            scene.damage(part);
            let drawn = r.frame(&mut scene).unwrap_or_else(|e| panic!("{name}: {e:?}")).expect("a picture");
            drawn.gone.0.signal(drawn.gone.1).unwrap();
        }
    }
}

#[test]
fn the_gpu_draws_them_as_the_cpu_does() {
    let all = desktops();
    std::thread::scope(|s| {
        for t in 0..4 {
            let all = &all;
            s.spawn(move || {
                let mut r = Renderer::new(software()).unwrap();
                // (Without optimization only some, as each takes seconds.)
                for lines in all.iter().skip(t).step_by(if cfg!(debug_assertions) { 32 } else { 4 }) {
                    let (name, mut scene) = build(lines);
                    let want = Cpu::new(&scene).draw(&mut scene).to_vec();
                    let far = apart(&frame(&mut r, &mut scene), &want).0;
                    assert!(far <= NEAR, "{name}: {far} apart");
                }
            });
        }
    });
}
