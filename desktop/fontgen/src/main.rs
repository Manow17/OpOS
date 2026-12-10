//! opos-fontgen: makes OpOS's fonts, Op Sans (regular and bold) and Op
//! Mono, and writes them as TrueType files.
//!
//! `cargo run -p opos-fontgen --release -- desktop/fonts` writes the files
//! (they are committed; a test checks that the generator still writes the
//! same bytes). `-- --preview DIR` also renders specimens of them with
//! OpOS's own rasterizer, as PNG files, to look at.
//!
//! The glyphs are designed for OpOS (`glyphs.rs`; Op Mono's box-drawing
//! characters and block elements in `boxes.rs`), as strokes on skeletons
//! (`shape.rs`); `write.rs` writes the TrueType tables.

mod boxes;
mod glyphs;
mod png;
mod shape;
mod write;

use glyphs::P;
use write::Info;

/// One font: its file name, its facts and its weights.
pub struct Def {
    pub file: &'static str,
    pub info: Info,
    pub p: fn() -> P,
}

fn info(family: &'static str, subfamily: &'static str, ps_name: &'static str, bold: bool, mono: bool) -> Info {
    Info {
        family,
        subfamily,
        ps_name,
        weight: if bold { 700 } else { 400 },
        bold,
        mono,
        upem: 2048,
        win_ascent: 1950,
        win_descent: 500,
        typo_ascender: 1560,
        typo_descender: -440,
        typo_line_gap: 450,
        hhea_ascender: 1950,
        hhea_descender: -500,
        hhea_line_gap: 67,
        x_height: 1090,
        cap_height: 1460,
        underline_pos: -210,
        underline_thickness: if bold { 200 } else { 130 },
        strikeout_pos: 560,
        strikeout_size: if bold { 248 } else { 152 },
        panose: [2, 11, if bold { 8 } else { 5 }, if mono { 9 } else { 3 }, 2, 2, 2, 2, 2, 4],
        family_class: 0x0800,
    }
}

pub fn defs() -> Vec<Def> {
    vec![
        Def { file: "OpSans-Regular.ttf", info: info("Op Sans", "Regular", "OpSans-Regular", false, false), p: P::sans_regular },
        Def { file: "OpSans-Bold.ttf", info: info("Op Sans", "Bold", "OpSans-Bold", true, false), p: P::sans_bold },
        Def { file: "OpMono-Regular.ttf", info: info("Op Mono", "Regular", "OpMono-Regular", false, true), p: P::mono },
    ]
}

/// Every font's file name and bytes.
pub fn make() -> Vec<(&'static str, Vec<u8>)> {
    defs().into_iter().map(|d| (d.file, write::font(&d.info, &glyphs::build(&(d.p)())))).collect()
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut out = None;
    let mut preview = None;
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--preview" {
            preview = args.get(i + 1).cloned();
            i += 2;
        } else {
            out = Some(args[i].clone());
            i += 1;
        }
    }
    let fonts = make();
    if args.first().map(String::as_str) == Some("--text") {
        // --text FONT_INDEX PPEM STRING: the string as characters.
        let fi: usize = args[1].parse().unwrap();
        let ppem: f64 = args[2].parse().unwrap();
        let face = opos_font::Face::new(opos_font::Data::Owned(fonts[fi].1.clone())).unwrap();
        let st = opos_font::Style::new(ppem);
        let (h, base) = ((ppem * 1.4) as i32, (ppem * 1.05) as i32);
        let mut rows = vec![vec![0u8; 400]; h as usize];
        let mut pen = 1;
        for ch in args[3].chars() {
            let g = face.font.glyph_index(ch as u32);
            let bm = face.render(g, &st);
            for r in 0..bm.height as i32 {
                for c in 0..bm.width as i32 {
                    let (x, y) = (pen + bm.left + c, base + bm.top + r);
                    if x >= 0 && y >= 0 && x < 400 && y < h {
                        let v = &mut rows[y as usize][x as usize];
                        *v = (*v).max(bm.data[(r * bm.width as i32 + c) as usize]);
                    }
                }
            }
            pen += face.advance_px(g, &st);
        }
        for r in rows {
            let line: String = r[..(pen as usize + 1).min(400)].iter().map(|&v| [' ', '.', ':', '+', '#'][(v as usize * 4 + 254) / 255]).collect();
            println!("|{line}|");
        }
        return;
    }
    if args.first().map(String::as_str) == Some("--dump") {
        // --dump FONT_INDEX CHAR PPEM: the fitted outline and the bitmap.
        let fi: usize = args[1].parse().unwrap();
        let ch = args[2].chars().next().unwrap();
        let ppem: f64 = args[3].parse().unwrap();
        let face = opos_font::Face::new(opos_font::Data::Owned(fonts[fi].1.clone())).unwrap();
        let g = face.font.glyph_index(ch as u32);
        for hint in [false, true] {
            let st = opos_font::Style { hint, ..opos_font::Style::new(ppem) };
            let o = face.scaled(g, &st);
            for c in &o.contours {
                println!("contour: {}", c.iter().map(|p| format!("({:.2},{:.2}{})", p.x, p.y, if p.on { "" } else { "~" })).collect::<Vec<_>>().join(" "));
            }
            let bm = face.render(g, &st);
            println!("hint={hint} left={} top={} {}x{}", bm.left, bm.top, bm.width, bm.height);
            for r in 0..bm.height {
                let row: String = (0..bm.width).map(|c| {
                    let v = bm.data[(r * bm.width + c) as usize];
                    [' ', '.', ':', '+', '#'][(v as usize * 4 + 254) / 255]
                }).collect();
                println!("|{row}|");
            }
        }
        return;
    }
    if let Some(dir) = &out {
        std::fs::create_dir_all(dir).expect("creating the output directory");
        for (name, data) in &fonts {
            let path = std::path::Path::new(dir).join(name);
            std::fs::write(&path, data).expect("writing a font");
            println!("{}: {} bytes", path.display(), data.len());
        }
    }
    if let Some(dir) = &preview {
        std::fs::create_dir_all(dir).expect("creating the preview directory");
        for (name, data) in &fonts {
            png::specimen(name, data, std::path::Path::new(dir));
        }
    }
    if out.is_none() && preview.is_none() {
        eprintln!("usage: opos-fontgen OUT_DIR [--preview DIR]");
        std::process::exit(2);
    }
}

#[cfg(test)]
mod tests {
    use opos_font::{Data, Face, Font, Style};

    /// The committed fonts are exactly what the generator makes.
    #[test]
    fn committed_fonts_are_the_generators_output() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../fonts");
        for (name, data) in super::make() {
            let have = std::fs::read(dir.join(name)).unwrap_or_default();
            assert!(have == data, "desktop/fonts/{name} is not what the generator makes: run `cargo run -p opos-fontgen --release -- desktop/fonts`");
        }
    }

    /// OpOS's reader reads them back: names, metrics, every character
    /// mapped, outlines that close and stay inside the font's box,
    /// composites resolved.
    #[test]
    fn the_reader_reads_the_fonts() {
        for (name, data) in super::make() {
            let f = Font::parse(Data::Owned(data.clone())).unwrap_or_else(|e| panic!("{name}: {e:?}"));
            let m = &f.metrics;
            assert_eq!(m.units_per_em, 2048);
            assert_eq!((m.win_ascent, m.win_descent), (1950, 500));
            assert!(f.family == "Op Sans" || f.family == "Op Mono", "{name}: family {:?}", f.family);
            for c in super::glyphs::charset(name.starts_with("OpMono")) {
                let g = f.glyph_index(c as u32);
                assert!(g != 0, "{name}: {c:?} is not mapped");
                let o = f.outline(g, None);
                if c != ' ' && c != '\u{A0}' {
                    assert!(!o.is_empty(), "{name}: {c:?} has no outline");
                }
                if let Some(b) = o.bounds() {
                    assert!(b.1 >= -f64::from(m.win_descent) && b.3 <= f64::from(m.win_ascent), "{name}: {c:?} leaves the font's height: {b:?}");
                }
                if f.metrics.fixed_pitch {
                    assert_eq!(f.advance(g), 1126, "{name}: {c:?}");
                }
            }
            // Render everything at a few sizes without a panic, and a
            // stroke has ink.
            let face = Face::new(Data::Owned(data)).unwrap();
            for ppem in [9.0, 12.0, 16.0, 33.0] {
                let st = Style::new(ppem);
                for c in super::glyphs::charset(name.starts_with("OpMono")) {
                    let bm = face.render(face.font.glyph_index(c as u32), &st);
                    if !matches!(c, ' ' | '\u{A0}') {
                        assert!(bm.data.iter().any(|&v| v > 0), "{name}: {c:?} at {ppem} has no ink");
                    }
                }
            }
        }
    }
}
