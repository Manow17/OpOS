//! Decode speed for a 1920x1080 picture in each format (ignored: run by
//! hand, and report the host's load with the figures):
//! `OPOS_WICIMG=path\to\wicimg.exe cargo test -p opos-image --release --
//! --ignored --nocapture decode_speed`. With the probe, the PNG and JPEG
//! files are Windows's own encodings and Windows's decode times of the
//! same files are printed too; without it, the test encoder's.

use super::enc::{pack_rows, Bmp, Jpeg, Mode, Png};
use super::picture;
use crate::decode;
use std::string::{String, ToString};
use std::time::Instant;
use std::vec::Vec;
use std::{format, println, vec};

fn time(name: &str, f: &[u8], runs: usize) {
    let mut t: Vec<f64> = (0..runs)
        .map(|_| {
            let s = Instant::now();
            let img = decode(f).unwrap_or_else(|e| panic!("{name}: {e}"));
            let d = s.elapsed().as_secs_f64() * 1000.0;
            assert_eq!((img.width, img.height), (1920, 1080));
            d
        })
        .collect();
    t.sort_by(|a, b| a.partial_cmp(b).unwrap());
    println!(
        "{name}: {} KiB, best {:.2} ms, median {:.2} ms ({:.0} Mpixel/s)",
        f.len() / 1024,
        t[0],
        t[runs / 2],
        1920.0 * 1080.0 / t[0] / 1000.0
    );
}

#[test]
#[ignore]
fn decode_speed() {
    let (w, h) = (1920usize, 1080usize);
    let pic = picture(w, h, 42);
    let runs = 15;
    let bgr: Vec<u32> = pic.iter().map(|p| (p[0] as u32) << 16 | (p[1] as u32) << 8 | p[2] as u32).collect();
    let bmp = Bmp { width: w as i32, height: h as i32, bpp: 24, compression: 0, header: 40, masks: [0; 4], palette: Vec::new(), clr_used: 0, data: pack_rows(&bgr, w, 24, false) };
    time("BMP 24-bit", &bmp.file(), runs);
    let bgra: Vec<u32> = bgr.iter().enumerate().map(|(i, &p)| ((i % 255) as u32) << 24 | p).collect();
    let bmp = Bmp { width: w as i32, height: -(h as i32), bpp: 32, compression: 3, header: 124, masks: [0xFF_0000, 0xFF00, 0xFF, 0xFF00_0000], palette: Vec::new(), clr_used: 0, data: pack_rows(&bgra, w, 32, true) };
    time("BMP 32-bit BGRA (V5)", &bmp.file(), runs);

    match std::env::var("OPOS_WICIMG") {
        Ok(probe) => {
            let tmp = std::env::temp_dir().join("opos-image-speed");
            std::fs::create_dir_all(&tmp).unwrap();
            let raw: Vec<u8> = pic.iter().flat_map(|p| [p[2], p[1], p[0]]).collect();
            let src = tmp.join("pic.bin");
            std::fs::write(&src, &raw).unwrap();
            let run = |args: &[&str]| -> String {
                let out = std::process::Command::new(&probe).args(args).output().unwrap();
                assert!(out.status.success(), "{args:?}");
                String::from_utf8_lossy(&out.stdout).to_string()
            };
            for (name, container, opts) in [
                ("PNG RGB (Windows's encoding)", "png", vec![]),
                ("PNG RGB interlaced (Windows's encoding)", "png", vec!["--interlace"]),
                ("JPEG 4:2:0 q90 (Windows's encoding)", "jpeg", vec!["--subsampling", "420", "--quality", "0.9"]),
                ("JPEG 4:4:4 q90 (Windows's encoding)", "jpeg", vec!["--subsampling", "444", "--quality", "0.9"]),
            ] {
                let file = tmp.join(format!("pic-{}.{container}", opts.join("")));
                let mut args = vec!["encode", container, "24bgr", "1920", "1080", src.to_str().unwrap(), file.to_str().unwrap()];
                args.extend(opts);
                run(&args);
                let f = std::fs::read(&file).unwrap();
                time(name, &f, runs);
                let out = run(&["decode", file.to_str().unwrap(), tmp.join("dec.bin").to_str().unwrap(), "--time", &runs.to_string()]);
                println!("    Windows (WIC, to 32bppBGRA): {}", out.lines().last().unwrap_or("").trim());
            }
        }
        Err(_) => {
            let samples: Vec<u16> = pic.iter().flat_map(|p| p.map(|c| c as u16)).collect();
            let png = Png { width: w, height: h, depth: 8, colour: 2, samples, palette: Vec::new(), trns: Vec::new(), interlace: false, filter: 4, mode: Mode::Dynamic, idat_size: 1 << 16, seed: 1 };
            time("PNG RGB (test encoder)", &png.file(), runs);
            let j = Jpeg { width: w, height: h, rgb: pic.clone(), sampling: vec![(2, 2), (1, 1), (1, 1)], quality: 90, restart: 0, separate: false, rgb_space: false };
            time("JPEG 4:2:0 q90 (test encoder)", &j.file(), runs);
        }
    }
}
