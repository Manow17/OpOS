//! A page on a screen of any size: its code at the right, as large as it
//! goes, its text at the left in as many columns as it needs.

use crate::qr::{self, Code};

/// Light modules the standard wants around a code.
const QUIET: usize = 4;
const MARGIN: usize = 8;

/// What a page is drawn with; the canvas is black before it.
pub trait Canvas {
    /// Width and height of a character, at scale 1.
    const CHARACTER: (usize, usize);

    fn rect(&mut self, x: usize, y: usize, width: usize, height: usize, white: bool);
    fn text(&mut self, x: usize, y: usize, scale: usize, text: &str);
}

/// Draws a page. `false` if the code does not fit with two pixels to a
/// module; the text is there all the same.
pub fn draw(canvas: &mut impl Canvas, (width, height): (usize, usize), page: &str, hint: &str) -> bool {
    let code = qr::encode(page.as_bytes());
    let side = code.as_ref().map_or(0, |c| draw_code(canvas, (width, height), c));
    draw_text(canvas, (width.saturating_sub(side), height), page, hint);
    side > 0
}

fn draw_code(canvas: &mut impl Canvas, (width, height): (usize, usize), code: &Code) -> usize {
    let modules = code.size + 2 * QUIET;
    // The text wants a third of the screen.
    let pixels = (height / modules).min(width * 2 / 3 / modules);
    if pixels < 2 {
        return 0;
    }
    let side = pixels * modules;
    let (left, top) = (width - side, (height - side) / 2);
    canvas.rect(left, top, side, side, true);
    for y in 0..code.size {
        let mut x = 0;
        while x < code.size {
            let dark = code.dark(x, y);
            let run = (x..code.size).take_while(|&i| code.dark(i, y) == dark).count();
            if dark {
                canvas.rect(left + (QUIET + x) * pixels, top + (QUIET + y) * pixels, run * pixels, pixels, false);
            }
            x += run;
        }
    }
    side
}

fn draw_text<C: Canvas>(canvas: &mut C, (width, height): (usize, usize), page: &str, hint: &str) {
    // The head and the hint have rows of their own.
    let head = page.lines().next().map_or(0, str::len).max(hint.len());
    let lines = page.lines().count().saturating_sub(1);
    let longest = page.lines().skip(1).map(str::len).max().unwrap_or(0) + 2;
    let fits = |scale: usize| {
        let columns = (width.saturating_sub(MARGIN) / (longest * C::CHARACTER.0 * scale)).max(1);
        let rows = (height.saturating_sub(2 * MARGIN) / (C::CHARACTER.1 * scale)).saturating_sub(3);
        (head.max(columns * longest) * C::CHARACTER.0 * scale + MARGIN <= width && columns * rows >= lines).then_some((scale, rows))
    };
    let small = (height.saturating_sub(2 * MARGIN) / C::CHARACTER.1).saturating_sub(3).max(1);
    let (scale, rows) = (1..=4).rev().find_map(fits).unwrap_or((1, small));
    let row = |r: usize| MARGIN + r * C::CHARACTER.1 * scale;
    for (i, line) in page.lines().enumerate() {
        let (x, y) = match i {
            0 => (0, row(0)),
            _ => ((i - 1) / rows * longest * C::CHARACTER.0 * scale, row(1 + (i - 1) % rows)),
        };
        canvas.text(MARGIN + x, y, scale, line);
    }
    canvas.text(MARGIN, row(rows + 2), scale, hint);
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::string::String;
    use std::vec::Vec;

    struct Picture {
        size: (usize, usize),
        white: Vec<bool>,
        texts: Vec<(usize, usize, usize, String)>,
    }

    impl Canvas for Picture {
        const CHARACTER: (usize, usize) = (6, 9);

        fn rect(&mut self, x: usize, y: usize, width: usize, height: usize, white: bool) {
            assert!(x + width <= self.size.0 && y + height <= self.size.1);
            for row in y..y + height {
                self.white[row * self.size.0 + x..][..width].fill(white);
            }
        }

        fn text(&mut self, x: usize, y: usize, scale: usize, text: &str) {
            self.texts.push((x, y, scale, text.into()));
        }
    }

    #[test]
    fn a_page_fits_every_usual_screen() {
        let text: String = (0..60).map(|i| std::format!("{:X} {:08X}\n", 0x7_0000 + 4 * i, i * 0x0123_4567)).collect();
        let page = &crate::text::pages(&text)[0];
        let code = qr::encode(page.as_bytes()).unwrap();
        for (size, pixels) in [((1280, 800), 7), ((1024, 768), 6), ((1920, 1080), 10), ((800, 600), 5), ((3840, 2160), 20), ((640, 480), 4)] {
            let mut p = Picture { size, white: std::vec![false; size.0 * size.1], texts: Vec::new() };
            assert!(draw(&mut p, size, page, "a key"));
            let side = (code.size + 8) * pixels;
            let (left, top) = (size.0 - side, (size.1 - side) / 2);
            for y in 0..code.size {
                for x in 0..code.size {
                    let at = (top + (y + 4) * pixels + pixels / 2) * size.0 + left + (x + 4) * pixels + pixels / 2;
                    assert_eq!(p.white[at], !code.dark(x, y), "{size:?} {x} {y}");
                }
            }
            assert_eq!(p.texts.len(), page.lines().count() + 1);
            if size.0 >= 800 {
                for (x, y, scale, text) in &p.texts[1..] {
                    assert!(x + text.len() * 6 * scale <= left && y + 9 * scale <= size.1, "{size:?} {text} {x} {y}");
                }
            }
        }
    }
}
