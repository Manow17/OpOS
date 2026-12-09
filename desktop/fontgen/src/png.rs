//! Specimens of the fonts as PNG images (stored deflate blocks: big files,
//! simple code), rendered with OpOS's own rasterizer, for looking at.

use opos_font::{Data, Face, Style};
use std::path::Path;

fn crc32(data: &[u8]) -> u32 {
    let mut c = 0xFFFF_FFFFu32;
    for &b in data {
        c ^= u32::from(b);
        for _ in 0..8 {
            c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
        }
    }
    !c
}

/// A greyscale image as PNG.
pub fn encode(w: u32, h: u32, px: &[u8]) -> Vec<u8> {
    let mut raw = Vec::new();
    for y in 0..h as usize {
        raw.push(0);
        raw.extend_from_slice(&px[y * w as usize..(y + 1) * w as usize]);
    }
    let mut z = vec![0x78, 0x01];
    for (i, chunk) in raw.chunks(65535).enumerate() {
        let last = (i + 1) * 65535 >= raw.len();
        z.push(u8::from(last));
        z.extend_from_slice(&(chunk.len() as u16).to_le_bytes());
        z.extend_from_slice(&(!(chunk.len() as u16)).to_le_bytes());
        z.extend_from_slice(chunk);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &x in &raw {
        a = (a + u32::from(x)) % 65521;
        b = (b + a) % 65521;
    }
    z.extend_from_slice(&((b << 16) | a).to_be_bytes());
    let mut out = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    let mut chunk = |kind: &[u8; 4], data: &[u8]| {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let mut c = kind.to_vec();
        c.extend_from_slice(data);
        out.extend_from_slice(&c);
        out.extend_from_slice(&crc32(&c).to_be_bytes());
    };
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&w.to_be_bytes());
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[8, 0, 0, 0, 0]);
    chunk(b"IHDR", &ihdr);
    chunk(b"IDAT", &z);
    chunk(b"IEND", &[]);
    out
}

struct Canvas {
    w: u32,
    h: u32,
    px: Vec<u8>,
}

impl Canvas {
    /// Draws `text` with its baseline at y, from x; returns the x after.
    fn text(&mut self, face: &Face, st: &Style, x: i32, y: i32, text: &str) -> i32 {
        let mut pen = x;
        for c in text.chars() {
            let g = face.font.glyph_index(c as u32);
            let bm = face.render(g, st);
            for r in 0..bm.height as i32 {
                for col in 0..bm.width as i32 {
                    let (px, py) = (pen + bm.left + col, y + bm.top + r);
                    if px < 0 || py < 0 || px >= self.w as i32 || py >= self.h as i32 {
                        continue;
                    }
                    let a = u32::from(bm.data[(r * bm.width as i32 + col) as usize]);
                    let i = (py as u32 * self.w + px as u32) as usize;
                    let d = u32::from(self.px[i]);
                    self.px[i] = ((d * (255 - a) + 127) / 255) as u8;
                }
            }
            pen += face.advance_px(g, st);
        }
        pen
    }
}

/// Where the zoomed part starts (a row of the specimen).
const ZOOM_Y: u32 = 0;

pub fn specimen(name: &str, data: &[u8], dir: &Path) {
    let face = Face::new(Data::Owned(data.to_vec())).expect("the font reads back");
    let (w, h) = (1400u32, 1500u32);
    let mut c = Canvas { w, h, px: vec![255; (w * h) as usize] };
    let lines = [
        "The quick brown fox jumps over the lazy dog. 0123456789",
        "THE QUICK BROWN FOX JUMPS OVER THE LAZY DOG! (Hamburgefonstiv)",
        "Notepad  File  Edit  Format  View  Help  Settings  OK  Cancel  Apply",
        "!\"#$%&'()*+,-./:;<=>?@[\\]^_`{|}~ \u{A1}\u{A2}\u{A3}\u{A4}\u{A5}\u{A6}\u{A7}\u{A8}\u{A9}\u{AA}\u{AB}\u{AC}\u{AE}\u{AF}\u{B0}\u{B1}\u{B2}\u{B3}\u{B4}\u{B5}\u{B6}\u{B7}\u{B8}\u{B9}\u{BA}\u{BB}\u{BC}\u{BD}\u{BE}\u{BF}",
        "\u{C0}\u{C1}\u{C2}\u{C3}\u{C4}\u{C5}\u{C6}\u{C7}\u{C8}\u{C9}\u{CA}\u{CB}\u{CC}\u{CD}\u{CE}\u{CF}\u{D0}\u{D1}\u{D2}\u{D3}\u{D4}\u{D5}\u{D6}\u{D7}\u{D8}\u{D9}\u{DA}\u{DB}\u{DC}\u{DD}\u{DE}\u{DF} \u{20AC}\u{2026}\u{2018}\u{2019}\u{201C}\u{201D}\u{2022}\u{2013}\u{2014}\u{2122}\u{2030}",
        "\u{E0}\u{E1}\u{E2}\u{E3}\u{E4}\u{E5}\u{E6}\u{E7}\u{E8}\u{E9}\u{EA}\u{EB}\u{EC}\u{ED}\u{EE}\u{EF}\u{F0}\u{F1}\u{F2}\u{F3}\u{F4}\u{F5}\u{F6}\u{F7}\u{F8}\u{F9}\u{FA}\u{FB}\u{FC}\u{FD}\u{FE}\u{FF} \u{160}\u{161}\u{17D}\u{17E}\u{178}\u{152}\u{153}\u{192}\u{2020}\u{2021}\u{2039}\u{203A}\u{201A}\u{201E}\u{2C6}\u{2DC}",
    ];
    let mut y = 20;
    for (ppem, hint) in [(11.0, true), (12.0, true), (13.0, true), (14.0, true), (16.0, true), (16.0, false), (20.0, true), (28.0, true)] {
        let mut st = Style::new(ppem);
        st.hint = hint;
        let lh = (ppem * 1.3) as i32 + 2;
        for l in &lines {
            y += lh;
            c.text(&face, &st, 10, y, l);
        }
        y += 8;
    }
    // Big glyphs.
    let big = Style { hint: false, ..Style::new(64.0) };
    let mut x = 10;
    y += 80;
    for ch in "AaBbegsR&@Q368%".chars() {
        x = c.text(&face, &big, x, y, &ch.to_string()) + 6;
    }
    let path = dir.join(format!("{}.png", name.trim_end_matches(".ttf")));
    std::fs::write(&path, encode(w, h, &c.px)).expect("writing a specimen");
    // A 3x zoom of the small sizes.
    let (zw, zh) = (900u32, 600u32);
    let mut z = vec![255u8; (zw * zh) as usize];
    for yy in 0..zh {
        for xx in 0..zw {
            let (sx, sy) = (xx / 4, yy / 4 + 20 + ZOOM_Y);
            z[(yy * zw + xx) as usize] = c.px[(sy * w + sx) as usize];
        }
    }
    std::fs::write(dir.join(format!("{}-zoom.png", name.trim_end_matches(".ttf"))), encode(zw, zh, &z)).expect("writing a zoom");
    println!("{}", path.display());
}
