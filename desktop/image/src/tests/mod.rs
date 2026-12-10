//! Host tests of the decoders against images with known pixels:
//!
//! * files made by the test encoders in [`enc`] (every BMP header, depth
//!   and compression; DEFLATE streams of every block type; PNG of every
//!   colour type, depth and filter, interlaced or not; baseline JPEG with
//!   every sampling, restart intervals and separate scans);
//! * files Windows encoded from known pixels with its own encoders (WIC,
//!   through `desktop/image/tools/wicimg.c`), in `desktop/image/testdata`,
//!   and Windows's own decoding of the JPEG files there ([`windows`]);
//! * truncated, damaged and mutated files, which must give errors without
//!   a panic or an allocation the limits do not allow ([`robust`]).

mod bmp;
pub mod enc;
mod jpeg;
mod png;
mod robust;
mod speed;
mod windows;

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::path::PathBuf;
use std::vec::Vec;

/// Counts the bytes each thread has allocated, and the most at once.
struct Counting;

std::thread_local! {
    static NOW: Cell<usize> = const { Cell::new(0) };
    static PEAK: Cell<usize> = const { Cell::new(0) };
}

fn track(add: usize, sub: usize) {
    let _ = NOW.try_with(|n| {
        let v = n.get().wrapping_add(add).wrapping_sub(sub);
        n.set(v);
        let _ = PEAK.try_with(|p| {
            if v > p.get() && v < usize::MAX / 2 {
                p.set(v)
            }
        });
    });
}

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        let p = unsafe { System.alloc(l) };
        if !p.is_null() {
            track(l.size(), 0);
        }
        p
    }
    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
        let p = unsafe { System.alloc_zeroed(l) };
        if !p.is_null() {
            track(l.size(), 0);
        }
        p
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        unsafe { System.dealloc(p, l) };
        track(0, l.size());
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, size: usize) -> *mut u8 {
        let q = unsafe { System.realloc(p, l, size) };
        if !q.is_null() {
            track(size, l.size());
        }
        q
    }
}

#[global_allocator]
static ALLOC: Counting = Counting;

/// Runs `f` and returns what it returned and the most bytes it had
/// allocated at once on this thread.
pub fn peak_of<T>(f: impl FnOnce() -> T) -> (T, usize) {
    let start = NOW.with(|n| n.get());
    PEAK.with(|p| p.set(start));
    let r = f();
    let peak = PEAK.with(|p| p.get());
    (r, peak.saturating_sub(start))
}

/// Straight BGRA from its parts.
pub fn argb(a: u8, r: u8, g: u8, b: u8) -> u32 {
    (a as u32) << 24 | (r as u32) << 16 | (g as u32) << 8 | b as u32
}

/// A test file in `desktop/image/testdata`.
pub fn testdata(name: &str) -> Vec<u8> {
    let p = testdata_dir().join(name);
    std::fs::read(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

pub fn testdata_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("testdata")
}

/// A picture with smooth gradients, sharp edges and some noise, as RGB.
pub fn picture(w: usize, h: usize, seed: u64) -> Vec<[u8; 3]> {
    let mut rng = enc::Rng(seed | 1);
    let mut out = Vec::with_capacity(w * h);
    for y in 0..h {
        for x in 0..w {
            let fx = x as f64 / w.max(2) as f64;
            let fy = y as f64 / h.max(2) as f64;
            let mut r = 40.0 + 180.0 * fx;
            let mut g = 30.0 + 160.0 * fy + 30.0 * (fx * 9.0).sin();
            let mut b = 200.0 - 150.0 * fx * fy;
            // A disc and a bar with hard edges, in strong colours.
            let (dx, dy) = (fx - 0.62, fy - 0.45);
            if dx * dx + dy * dy < 0.05 {
                r = 230.0;
                g = 40.0;
                b = 50.0;
            }
            if (0.15..0.3).contains(&fx) && fy > 0.5 {
                r = 20.0;
                g = 200.0;
                b = 60.0;
            }
            let n = (rng.below(13) as f64) - 6.0;
            let c = |v: f64| (v + n).round().clamp(0.0, 255.0) as u8;
            out.push([c(r), c(g), c(b)]);
        }
    }
    out
}

#[test]
fn zigzag_order() {
    // T.81 Figure 5's first and last positions.
    let z = crate::jpeg::ZIGZAG;
    assert_eq!(&z[..10], &[0, 1, 8, 16, 9, 2, 3, 10, 17, 24]);
    assert_eq!(&z[55..], &[46, 53, 60, 61, 54, 47, 55, 62, 63]);
    let mut seen = [false; 64];
    for &i in &z {
        assert!(!seen[i as usize]);
        seen[i as usize] = true;
    }
}

#[test]
fn info_and_formats() {
    use crate::{info, Format, Info};
    let bmp = enc::Bmp {
        width: 3,
        height: -2,
        bpp: 24,
        compression: 0,
        header: 40,
        masks: [0; 4],
        palette: Vec::new(),
        clr_used: 0,
        data: std::vec![0; 24],
    }
    .file();
    assert_eq!(info(&bmp), Ok(Info { format: Format::Bmp, width: 3, height: 2 }));
    let png = enc::Png {
        width: 5,
        height: 7,
        depth: 8,
        colour: 0,
        samples: std::vec![0; 35],
        palette: Vec::new(),
        trns: Vec::new(),
        interlace: false,
        filter: 0,
        mode: enc::Mode::Stored,
        idat_size: 100,
        seed: 1,
    }
    .file();
    assert_eq!(info(&png), Ok(Info { format: Format::Png, width: 5, height: 7 }));
    let jpg = enc::Jpeg {
        width: 9,
        height: 4,
        rgb: std::vec![[1, 2, 3]; 36],
        sampling: std::vec![(1, 1)],
        quality: 90,
        restart: 0,
        separate: false,
        rgb_space: false,
    }
    .file();
    assert_eq!(info(&jpg), Ok(Info { format: Format::Jpeg, width: 9, height: 4 }));
    assert_eq!(info(b"GIF89a...."), Err(crate::Error::UnknownFormat));
    assert_eq!(crate::decode(b""), Err(crate::Error::UnknownFormat));
}

#[test]
fn into_gfx_premultiplies() {
    let img = crate::Image { width: 2, height: 1, pixels: std::vec![argb(128, 255, 100, 0), argb(255, 1, 2, 3)], alpha: true };
    let g = img.into_gfx();
    assert!(!g.opaque);
    assert_eq!(g.pixels, std::vec![argb(128, 128, 50, 0), argb(255, 1, 2, 3)]);
    let img = crate::Image { width: 1, height: 1, pixels: std::vec![argb(255, 9, 8, 7)], alpha: false };
    assert!(img.into_gfx().opaque);
}
