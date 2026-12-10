//! The glyph designs of Op Sans and Op Mono.
//!
//! Each glyph is drawn as strokes on a skeleton: stems, bars, slanted
//! strokes and elliptical arcs, centred on the skeleton's lines, with the
//! stroke weights of the font ([`P`]). Regular and bold share their
//! skeletons (bold strokes are heavier and bodies a little wider); Op Mono
//! uses the same designs fitted into one advance width, with slab serifs
//! on the narrow letters. Accented letters are composite glyphs: the base
//! letter and an accent glyph placed over its middle.
//!
//! Coordinates are font units (2048 per em), y up, baseline at 0. Each
//! design draws in its own x frame; the side bearings are added
//! afterwards from the ink's bounds ([`Adv`]).

use crate::shape::*;
use crate::write::{Body, Comp, Glyph};

/// A font's weights and heights.
pub struct P {
    /// Vertical stems.
    pub v: f64,
    /// Horizontal strokes.
    pub h: f64,
    /// Curves where they run vertically and horizontally.
    pub tv: f64,
    pub th: f64,
    /// Slanted strokes, across.
    pub dv: f64,
    pub xh: f64,
    pub ch: f64,
    pub asc: f64,
    pub desc: f64,
    /// How far round letters go past the flat heights.
    pub ov: f64,
    /// Width added to the skeletons of the bold.
    pub wx: f64,
    /// Op Mono: every advance is `adv`.
    pub mono: bool,
    pub adv: f64,
    /// Side bearings: straight sides, round sides, slanted sides.
    pub sb_s: f64,
    pub sb_r: f64,
    pub sb_d: f64,
    /// The figures' (tabular) advance.
    pub fig: f64,
}

impl P {
    pub fn sans_regular() -> P {
        P {
            v: 176.0,
            h: 152.0,
            tv: 186.0,
            th: 142.0,
            dv: 172.0,
            xh: 1090.0,
            ch: 1460.0,
            asc: 1560.0,
            desc: -430.0,
            ov: 22.0,
            wx: 0.0,
            mono: false,
            adv: 0.0,
            sb_s: 140.0,
            sb_r: 86.0,
            sb_d: 24.0,
            fig: 1080.0,
        }
    }

    pub fn sans_bold() -> P {
        P { v: 300.0, h: 248.0, tv: 312.0, th: 232.0, dv: 290.0, wx: 70.0, sb_s: 120.0, sb_r: 76.0, sb_d: 20.0, fig: 1150.0, ..P::sans_regular() }
    }

    pub fn mono() -> P {
        P { v: 170.0, h: 150.0, tv: 178.0, th: 140.0, dv: 166.0, mono: true, adv: 1126.0, fig: 1126.0, ..P::sans_regular() }
    }

    /// A skeleton width: the sans one (wider in bold), or the mono one.
    fn w(&self, sans: f64, mono: f64) -> f64 {
        if self.mono { mono } else { sans + self.wx }
    }

    /// The skeleton height of a curve whose ink reaches `y` at its top.
    fn top(&self, y: f64) -> f64 {
        y - self.th / 2.0
    }

    fn bot(&self, y: f64) -> f64 {
        y + self.th / 2.0
    }
}

/// How a glyph's advance is made.
#[derive(Clone, Copy, Debug)]
pub enum Adv {
    /// Side bearings left and right of the ink.
    Ink(f64, f64),
    /// A fixed advance with the ink centred (figures, mono).
    Fixed(f64),
    /// A fixed advance, the drawing left where it is (spaces).
    Raw(f64),
}

/// Collects a glyph's contours.
struct B<'a> {
    p: &'a P,
    c: Vec<Contour>,
}

impl B<'_> {
    /// A vertical stem centred on x.
    fn vst(&mut self, x: f64, y0: f64, y1: f64) {
        let v = self.p.v;
        self.c.push(rect(x - v / 2.0, y0, x + v / 2.0, y1));
    }

    fn vst_w(&mut self, x: f64, y0: f64, y1: f64, w: f64) {
        self.c.push(rect(x - w / 2.0, y0, x + w / 2.0, y1));
    }

    /// A horizontal bar centred on y.
    fn hst(&mut self, x0: f64, x1: f64, y: f64) {
        let h = self.p.h;
        self.c.push(rect(x0, y - h / 2.0, x1, y + h / 2.0));
    }

    fn hst_w(&mut self, x0: f64, x1: f64, y: f64, t: f64) {
        self.c.push(rect(x0, y - t / 2.0, x1, y + t / 2.0));
    }

    /// An elliptical stroke on the skeleton (cx, cy, rx, ry).
    fn arc(&mut self, cx: f64, cy: f64, rx: f64, ry: f64, a0: f64, a1: f64) {
        self.c.push(arc(cx, cy, rx, ry, a0, a1, self.p.tv, self.p.th));
    }

    fn arc_w(&mut self, cx: f64, cy: f64, rx: f64, ry: f64, a0: f64, a1: f64, tv: f64, th: f64) {
        self.c.push(arc(cx, cy, rx, ry, a0, a1, tv, th));
    }

    /// A ring whose ink spans y0..y1 vertically, skeleton half-width rx.
    fn oval(&mut self, cx: f64, y0: f64, y1: f64, rx: f64) {
        let p = self.p;
        let (cy, ry) = ((y0 + y1) / 2.0, (y1 - y0) / 2.0 - p.th / 2.0);
        self.c.extend(ring(cx, cy, rx, ry, p.tv, p.th));
    }

    fn oval_w(&mut self, cx: f64, y0: f64, y1: f64, rx: f64, tv: f64, th: f64) {
        let (cy, ry) = ((y0 + y1) / 2.0, (y1 - y0) / 2.0 - th / 2.0);
        self.c.extend(ring(cx, cy, rx, ry, tv, th));
    }

    /// A slanted stroke.
    fn ln(&mut self, a: (f64, f64), b: (f64, f64), ca: Cut, cb: Cut) {
        self.c.push(stroke(a, b, self.p.dv, ca, cb));
    }

    fn ln_w(&mut self, a: (f64, f64), b: (f64, f64), w: f64, ca: Cut, cb: Cut) {
        self.c.push(stroke(a, b, w, ca, cb));
    }

    /// A round dot.
    fn dot(&mut self, cx: f64, cy: f64) {
        let r = self.dot_r();
        self.c.push(disc(cx, cy, r, r));
    }

    fn dot_r(&self) -> f64 {
        self.p.v * 0.62 + 6.0
    }

    /// Half the height of a slanted stroke's vertical cut.
    fn fh(&self, a: (f64, f64), b: (f64, f64)) -> f64 {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        self.p.dv * (dx * dx + dy * dy).sqrt() / dx.abs().max(1e-9) / 2.0
    }

    /// Half the horizontal width of a slanted stroke from a to b.
    fn hw(&self, a: (f64, f64), b: (f64, f64)) -> f64 {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        self.p.dv * (dx * dx + dy * dy).sqrt() / dy.abs().max(1e-9) / 2.0
    }
}

/// The shoulder of n, h, m: the height where the arch meets the right
/// stem, and the arch's vertical radius, for stems `w` apart.
fn shoulder(p: &P, w: f64) -> (f64, f64) {
    let top = p.top(p.xh + p.ov * 0.5);
    let ry = (w / 2.0 * 0.80).min(top - 260.0);
    (top - ry, ry)
}

fn rot(cs: Vec<Contour>, cx: f64, cy: f64) -> Vec<Contour> {
    cs.iter().map(|c| rotate180(c, cx, cy)).collect()
}

fn mirror(cs: Vec<Contour>, axis: f64) -> Vec<Contour> {
    cs.iter().map(|c| mirror_x(c, axis)).collect()
}

/// A point on the ellipse (cx, cy, rx, ry) at `a` degrees.
fn at(cx: f64, cy: f64, rx: f64, ry: f64, a: f64) -> (f64, f64) {
    let r = a.to_radians();
    (cx + rx * r.cos(), cy + ry * r.sin())
}

/// The design of a character drawn with strokes, or None.
pub fn design(ch: char, p: &P) -> Option<(Vec<Contour>, Adv)> {
    let mut b = B { p, c: Vec::new() };
    let (v, h, xh, cap, asc, desc, o) = (p.v, p.h, p.xh, p.ch, p.asc, p.desc, p.ov);
    let (s, r, d) = (p.sb_s, p.sb_r, p.sb_d);
    let ink = |l: f64, rr: f64| Adv::Ink(l, rr);
    let adv = match ch {
        ' ' | '\u{A0}' => return Some((Vec::new(), Adv::Raw(if p.mono { p.adv } else { 520.0 + p.wx * 0.5 }))),
        // ---------------------------------------------------- lowercase
        'n' | 'h' => {
            let w = p.w(650.0, 640.0);
            let (yj, ry) = shoulder(p, w);
            b.vst(0.0, 0.0, if ch == 'h' { asc } else { xh });
            b.vst(w, 0.0, yj);
            b.arc(w / 2.0, yj, w / 2.0, ry, 0.0, 180.0);
            ink(s, s)
        }
        'm' => {
            let w = p.w(1060.0, 820.0);
            let (yj, ry) = shoulder(p, w / 2.0);
            b.vst(0.0, 0.0, xh);
            b.vst(w / 2.0, 0.0, yj);
            b.vst(w, 0.0, yj);
            b.arc(w / 4.0, yj, w / 4.0, ry, 0.0, 180.0);
            b.arc(w * 0.75, yj, w / 4.0, ry, 0.0, 180.0);
            ink(s, s)
        }
        'u' => {
            let w = p.w(650.0, 640.0);
            let (yj, ry) = shoulder(p, w);
            let mut n = B { p, c: Vec::new() };
            n.vst(0.0, 0.0, xh);
            n.vst(w, 0.0, yj);
            n.arc(w / 2.0, yj, w / 2.0, ry, 0.0, 180.0);
            b.c = rot(n.c, w / 2.0, xh / 2.0);
            ink(s, s)
        }
        'r' => {
            let rx = p.w(300.0, 330.0);
            let (yj, ry) = shoulder(p, rx * 2.0);
            if p.mono {
                b.vst(0.0, 0.0, xh);
                b.hst(-280.0, 300.0, h / 2.0);
                b.hst(-280.0, 0.0, xh - h / 2.0);
            } else {
                b.vst(0.0, 0.0, xh);
            }
            b.arc(rx, yj, rx, ry, 62.0, 180.0);
            ink(s, d + 30.0)
        }
        'i' | 'l' | '\u{131}' => {
            let top = if ch == 'l' { asc } else { xh };
            b.vst(0.0, 0.0, top);
            if p.mono {
                b.hst(-300.0, 0.0, top - h / 2.0);
                b.hst(-320.0, 320.0, h / 2.0);
            }
            if ch == 'i' {
                let rr = b.dot_r();
                b.dot(0.0, asc - rr - 10.0);
            }
            ink(s, s)
        }
        'j' => {
            let rj = p.w(230.0, 300.0);
            let bottom = p.bot(desc);
            let cy = bottom + (rj * 0.9).min(0.0 - bottom - 60.0);
            b.vst(0.0, cy, xh);
            b.arc(-rj, cy, rj, cy - bottom, -115.0, 0.0);
            if p.mono {
                b.hst(-300.0, 0.0, xh - h / 2.0);
            }
            let rr = b.dot_r();
            b.dot(0.0, asc - rr - 10.0);
            ink(if p.mono { s } else { -20.0 }, s)
        }
        't' => {
            let rt = p.w(250.0, 300.0);
            let yh = 240.0 + p.wx;
            b.vst(0.0, yh, asc - 220.0);
            b.hst(-v / 2.0 - p.w(190.0, 280.0), v / 2.0 + p.w(300.0, 330.0), xh - h / 2.0);
            b.arc(rt, yh, rt, yh - p.bot(-o), 180.0, 288.0);
            ink(d + 30.0, d + 10.0)
        }
        'f' => {
            let rf = p.w(270.0, 330.0);
            let yt = asc - 260.0;
            b.vst(0.0, 0.0, yt);
            b.arc(rf, yt, rf, p.top(asc + o * 0.5) - yt, 72.0, 180.0);
            b.hst(-v / 2.0 - p.w(180.0, 300.0), v / 2.0 + p.w(290.0, 300.0), xh - h / 2.0);
            if p.mono {
                b.hst(-320.0, 320.0, h / 2.0);
            }
            ink(d + 30.0, d)
        }
        'k' => {
            let w = p.w(560.0, 620.0);
            let yk = 300.0;
            b.vst(0.0, 0.0, asc);
            let (a0, a1) = ((0.0, yk), (w, xh));
            b.ln(a0, a1, Cut::V, Cut::H);
            let t = 0.42;
            let m = (a0.0 + (a1.0 - a0.0) * t, a0.1 + (a1.1 - a0.1) * t);
            b.ln(m, (w + 30.0, 0.0), Cut::P, Cut::H);
            ink(s, d)
        }
        'v' => {
            let w = p.w(820.0, 820.0);
            b.ln((w / 2.0, 0.0), (0.0, xh), Cut::H, Cut::H);
            b.ln((w / 2.0, 0.0), (w, xh), Cut::H, Cut::H);
            ink(d, d)
        }
        'w' => {
            let w = p.w(1320.0, 900.0);
            let dw = p.dv * if p.mono { 0.82 } else { 0.94 };
            b.ln_w((0.0, xh), (w * 0.25, 0.0), dw, Cut::H, Cut::H);
            b.ln_w((w * 0.25, 0.0), (w * 0.5, xh), dw, Cut::H, Cut::H);
            b.ln_w((w * 0.5, xh), (w * 0.75, 0.0), dw, Cut::H, Cut::H);
            b.ln_w((w * 0.75, 0.0), (w, xh), dw, Cut::H, Cut::H);
            ink(d, d)
        }
        'x' => {
            let w = p.w(800.0, 800.0);
            b.ln((0.0, 0.0), (w, xh), Cut::H, Cut::H);
            b.ln((w, 0.0), (0.0, xh), Cut::H, Cut::H);
            ink(d, d)
        }
        'y' => {
            let w = p.w(840.0, 840.0);
            b.ln((w * 0.5, 0.0), (0.0, xh), Cut::H, Cut::H);
            let xd = w * 0.5 + (w * 0.5) * (desc / xh);
            b.ln((xd, desc), (w, xh), Cut::H, Cut::H);
            ink(d, d)
        }
        'z' => {
            let w = p.w(700.0, 740.0);
            b.hst(0.0, w, xh - h / 2.0);
            b.hst(0.0, w, h / 2.0);
            let (a, c) = ((0.0, h / 2.0), (w, xh - h / 2.0));
            let hw = b.hw(a, c);
            b.ln((a.0 + hw, a.1), (c.0 - hw, c.1), Cut::H, Cut::H);
            ink(d + 50.0, d + 50.0)
        }
        'o' => {
            let w = p.w(770.0, 720.0);
            b.oval(w / 2.0, -o, xh + o, w / 2.0);
            ink(r, r)
        }
        'c' => {
            let w = p.w(720.0, 700.0);
            let ry = (xh + 2.0 * o) / 2.0 - p.th / 2.0;
            b.arc(w / 2.0, xh / 2.0, w / 2.0, ry, 48.0, 312.0);
            ink(r, r - 20.0)
        }
        'e' => {
            let w = p.w(750.0, 720.0);
            let ry = (xh + 2.0 * o) / 2.0 - p.th / 2.0;
            b.arc(w / 2.0, xh / 2.0, w / 2.0, ry, 0.0, 322.0);
            b.hst(0.0, w + p.tv / 2.0, xh / 2.0 + h / 2.0);
            ink(r, r)
        }
        'a' => {
            let w = p.w(640.0, 640.0);
            let ya = xh * 0.6;
            let top = p.top(xh + o);
            b.vst(w, 0.0, ya);
            b.arc(w / 2.0 + 10.0, ya, w / 2.0 - 10.0, top - ya, 0.0, 152.0);
            let bt = xh * 0.6;
            b.oval(w * 0.5, -o, bt, w * 0.5);
            ink(r, s)
        }
        'b' | 'd' | 'p' | 'q' => {
            let w = p.w(720.0, 680.0);
            b.oval(w / 2.0, -o, xh + o, w / 2.0);
            let x = if ch == 'b' || ch == 'p' { 0.0 } else { w };
            if ch == 'b' || ch == 'd' {
                b.vst(x, 0.0, asc);
            } else {
                b.vst(x, desc, xh);
            }
            if ch == 'b' || ch == 'p' { ink(s, r) } else { ink(r, s) }
        }
        'g' => {
            let w = p.w(720.0, 680.0);
            let gy = -110.0;
            b.oval(w / 2.0, -o + 10.0, xh + o, w / 2.0);
            b.vst(w, gy, xh);
            let bottom = p.bot(desc - o);
            b.arc(w / 2.0, gy, w / 2.0, gy - bottom, 205.0, 360.0);
            ink(r, s)
        }
        's' => {
            let w = p.w(600.0, 620.0);
            s_shape(&mut b, w, xh, 0.0);
            ink(r - 6.0, r - 6.0)
        }
        // ---------------------------------------------------- uppercase
        'H' => {
            let w = p.w(900.0, 700.0);
            b.vst(0.0, 0.0, cap);
            b.vst(w, 0.0, cap);
            b.hst(0.0, w, cap * 0.5);
            ink(s, s)
        }
        'I' => {
            b.vst(0.0, 0.0, cap);
            if p.mono {
                b.hst(-300.0, 300.0, cap - h / 2.0);
                b.hst(-300.0, 300.0, h / 2.0);
            }
            ink(s, s)
        }
        'L' => {
            b.vst(0.0, 0.0, cap);
            b.hst(-v / 2.0, p.w(620.0, 640.0), h / 2.0);
            ink(s, d + 30.0)
        }
        'E' | 'F' => {
            let w = p.w(660.0, 660.0);
            b.vst(0.0, 0.0, cap);
            b.hst(-v / 2.0, w, cap - h / 2.0);
            b.hst(-v / 2.0, w * 0.92, cap * if ch == 'E' { 0.52 } else { 0.5 });
            if ch == 'E' {
                b.hst(-v / 2.0, w, h / 2.0);
            }
            ink(s, d + 40.0)
        }
        'T' => {
            let w = p.w(940.0, 860.0);
            b.vst(w / 2.0, 0.0, cap);
            b.hst(0.0, w, cap - h / 2.0);
            ink(d + 10.0, d + 10.0)
        }
        'O' | 'Q' => {
            let w = p.w(1080.0, 760.0);
            b.oval(w / 2.0, -o, cap + o, w / 2.0);
            if ch == 'Q' {
                b.ln((w * 0.6, cap * 0.18), (w + p.tv * 0.2, -cap * 0.14), Cut::P, Cut::H);
            }
            ink(r, r)
        }
        'C' | 'G' => {
            let w = p.w(980.0, 760.0);
            let ry = (cap + 2.0 * o) / 2.0 - p.th / 2.0;
            if ch == 'C' {
                b.arc(w / 2.0, cap / 2.0, w / 2.0, ry, 46.0, 314.0);
                ink(r, r - 10.0)
            } else {
                b.arc(w / 2.0, cap / 2.0, w / 2.0, ry, 44.0, 360.0);
                b.hst(w * 0.56, w + p.tv / 2.0, cap / 2.0 - h / 2.0);
                ink(r, r)
            }
        }
        'D' => {
            let w = p.w(920.0, 720.0);
            let ry = cap / 2.0 - p.th / 2.0;
            let rx = (w * 0.58).min(ry * 1.1);
            b.vst(0.0, 0.0, cap);
            b.hst_w(-v / 2.0, w - rx, cap - p.th / 2.0, p.th);
            b.hst_w(-v / 2.0, w - rx, p.th / 2.0, p.th);
            b.arc(w - rx, cap / 2.0, rx, ry, -90.0, 90.0);
            ink(s, r)
        }
        'P' | 'R' | 'B' => {
            let w = p.w(if ch == 'B' { 800.0 } else { 790.0 }, 700.0);
            let ym = cap * if ch == 'B' { 0.54 } else { 0.46 };
            b.vst(0.0, 0.0, cap);
            // The upper bowl: from the top bar to the middle one.
            let (t, m) = (cap - p.th / 2.0, ym);
            let ry = (t - m) / 2.0;
            let wu = if ch == 'B' { w - 60.0 } else { w };
            let rx = ry.min(wu * 0.5);
            b.hst_w(-v / 2.0, wu - rx, t, p.th);
            b.hst_w(-v / 2.0, wu - rx, m, p.th);
            b.arc(wu - rx, (t + m) / 2.0, rx, ry, -90.0, 90.0);
            if ch == 'B' {
                let bb = p.th / 2.0;
                let ry2 = (m - bb) / 2.0;
                let rx2 = ry2.min(w * 0.5);
                b.hst_w(-v / 2.0, w - rx2, bb, p.th);
                b.arc(w - rx2, (m + bb) / 2.0, rx2, ry2, -90.0, 90.0);
            }
            if ch == 'R' {
                b.ln((wu - rx - 20.0, m), (w + 30.0, 0.0), Cut::H, Cut::H);
            }
            ink(s, if ch == 'R' { d } else { r })
        }
        'S' => {
            let w = p.w(820.0, 700.0);
            s_shape(&mut b, w, cap, 0.0);
            ink(r - 4.0, r - 4.0)
        }
        'U' => {
            let w = p.w(880.0, 680.0);
            let bottom = p.bot(-o);
            let ry = (w / 2.0 * 0.95).min(cap * 0.4);
            let yj = bottom + ry;
            b.vst(0.0, yj, cap);
            b.vst(w, yj, cap);
            b.arc(w / 2.0, yj, w / 2.0, ry, 180.0, 360.0);
            ink(s, s)
        }
        'J' => {
            let w = p.w(560.0, 620.0);
            let bottom = p.bot(-o);
            let ry = w / 2.0 * 0.95;
            let yj = bottom + ry;
            b.vst(w, yj, cap);
            b.arc(w / 2.0, yj, w / 2.0, ry, 200.0, 360.0);
            if p.mono {
                b.hst(w - 300.0, w + v / 2.0, cap - h / 2.0);
            }
            ink(d + 20.0, s)
        }
        'K' => {
            let w = p.w(820.0, 760.0);
            b.vst(0.0, 0.0, cap);
            let (a0, a1) = ((0.0, cap * 0.3), (w, cap));
            b.ln(a0, a1, Cut::V, Cut::H);
            let t = 0.4;
            let m = (a0.0 + (a1.0 - a0.0) * t, a0.1 + (a1.1 - a0.1) * t);
            b.ln(m, (w + 40.0, 0.0), Cut::P, Cut::H);
            ink(s, d)
        }
        'A' => {
            let w = p.w(1160.0, 940.0);
            b.ln((0.0, 0.0), (w / 2.0, cap), Cut::H, Cut::H);
            b.ln((w, 0.0), (w / 2.0, cap), Cut::H, Cut::H);
            b.hst(w * 0.24, w * 0.76, cap * 0.3);
            ink(d, d)
        }
        'V' => {
            let w = p.w(1120.0, 940.0);
            b.ln((0.0, cap), (w / 2.0, 0.0), Cut::H, Cut::H);
            b.ln((w, cap), (w / 2.0, 0.0), Cut::H, Cut::H);
            ink(d, d)
        }
        'W' => {
            let w = p.w(1700.0, 980.0);
            let dw = p.dv * if p.mono { 0.8 } else { 1.0 };
            b.ln_w((0.0, cap), (w * 0.24, 0.0), dw, Cut::H, Cut::H);
            b.ln_w((w * 0.24, 0.0), (w * 0.5, cap), dw, Cut::H, Cut::H);
            b.ln_w((w * 0.5, cap), (w * 0.76, 0.0), dw, Cut::H, Cut::H);
            b.ln_w((w * 0.76, 0.0), (w, cap), dw, Cut::H, Cut::H);
            ink(d, d)
        }
        'X' => {
            let w = p.w(1040.0, 900.0);
            b.ln((0.0, 0.0), (w, cap), Cut::H, Cut::H);
            b.ln((w, 0.0), (0.0, cap), Cut::H, Cut::H);
            ink(d, d)
        }
        'Y' => {
            let w = p.w(1040.0, 900.0);
            let yj = cap * 0.44;
            b.ln((0.0, cap), (w / 2.0, yj), Cut::H, Cut::V);
            b.ln((w, cap), (w / 2.0, yj), Cut::H, Cut::V);
            b.vst(w / 2.0, 0.0, yj);
            ink(d, d)
        }
        'Z' => {
            let w = p.w(900.0, 760.0);
            b.hst(0.0, w, cap - h / 2.0);
            b.hst(0.0, w, h / 2.0);
            let (a, c) = ((0.0, h / 2.0), (w, cap - h / 2.0));
            let hw = b.hw(a, c);
            b.ln((a.0 + hw, a.1), (c.0 - hw, c.1), Cut::H, Cut::H);
            ink(d + 40.0, d + 40.0)
        }
        'M' => {
            let w = p.w(1200.0, 820.0);
            let dw = p.dv * if p.mono { 0.8 } else { 0.95 };
            b.vst(0.0, 0.0, cap);
            b.vst(w, 0.0, cap);
            let (t0, m) = ((0.0, cap), (w / 2.0, 0.0));
            let hw = dw * ((m.0 - t0.0).powi(2) + cap * cap).sqrt() / cap / 2.0;
            b.ln_w((-v / 2.0 + hw, cap), m, dw, Cut::H, Cut::H);
            b.ln_w((w + v / 2.0 - hw, cap), m, dw, Cut::H, Cut::H);
            ink(s, s)
        }
        'N' => {
            let w = p.w(900.0, 700.0);
            b.vst(0.0, 0.0, cap);
            b.vst(w, 0.0, cap);
            let hw = p.dv * ((w * w + cap * cap).sqrt()) / cap / 2.0;
            b.ln((-v / 2.0 + hw, cap), (w + v / 2.0 - hw, 0.0), Cut::H, Cut::H);
            ink(s, s)
        }
        // ------------------------------------------------------ figures
        '0' => {
            b.oval(0.0, -o, cap + o, p.w(370.0, 350.0));
            if p.mono {
                b.c.push(disc(0.0, cap / 2.0, v * 0.55, v * 0.85));
            }
            Adv::Fixed(p.fig)
        }
        '1' => {
            b.vst(0.0, 0.0, cap);
            let a = (-p.w(330.0, 300.0), cap - 330.0);
            let fh = b.fh(a, (0.0, cap));
            b.ln(a, (0.0, cap - fh), Cut::P, Cut::V);
            if p.mono {
                b.hst(-320.0, 320.0, h / 2.0);
            }
            Adv::Fixed(p.fig)
        }
        '2' => {
            let w = p.w(640.0, 620.0);
            let top = p.top(cap + o);
            let ry = cap * 0.27;
            let (cx, cy) = (w / 2.0, top - ry);
            b.arc(cx, cy, w / 2.0, ry, -35.0, 162.0);
            let st = at(cx, cy, w / 2.0, ry, -35.0);
            let hw = b.hw(st, (0.0, h / 2.0));
            b.ln(st, (-v / 2.0 + hw, h / 2.0), Cut::P, Cut::H);
            b.hst(-v / 2.0, w + p.tv / 2.0, h / 2.0);
            Adv::Fixed(p.fig)
        }
        '3' => {
            let w = p.w(620.0, 600.0);
            let (top, bot) = (p.top(cap + o), p.bot(-o));
            let ym = cap * 0.56;
            let (ru, rl) = ((top - ym) / 2.0, (ym - bot) / 2.0);
            b.arc(w * 0.5, ym + ru, w * 0.46, ru, -90.0, 150.0);
            b.arc(w * 0.5, ym - rl, w * 0.5, rl, -150.0, 90.0);
            b.hst_w(w * 0.5 - 140.0, w * 0.5, ym, p.th);
            Adv::Fixed(p.fig)
        }
        '4' => {
            let w = p.w(720.0, 700.0);
            let (xs, yb) = (w * 0.7, cap * 0.3);
            b.vst(xs, 0.0, cap);
            let hw = b.hw((xs, cap), (0.0, yb));
            let fh = b.fh((xs, cap), (0.0, yb));
            b.ln((xs, cap - fh), (hw - v / 2.0, yb), Cut::V, Cut::H);
            b.hst(-v / 2.0, w + 20.0, yb);
            Adv::Fixed(p.fig)
        }
        '5' => {
            let w = p.w(640.0, 620.0);
            let (bot, tb) = (p.bot(-o), cap * 0.62);
            let ry = (tb - bot) / 2.0;
            let (cx, cy, rx) = (w / 2.0, (tb + bot) / 2.0, w / 2.0);
            b.arc(cx, cy, rx, ry, -150.0, 128.0);
            let k = at(cx, cy, rx, ry, 128.0);
            b.ln((k.0 + 20.0, cap - h / 2.0), k, Cut::H, Cut::P);
            b.hst(k.0 + 20.0 - b.hw((k.0, cap), k), w + 10.0, cap - h / 2.0);
            Adv::Fixed(p.fig)
        }
        '6' | '9' => {
            let w = p.w(660.0, 640.0);
            let top = p.top(cap + o);
            let bt = cap * 0.62;
            let rx = w / 2.0;
            let cyb = (bt - o) / 2.0;
            let mut g = B { p, c: Vec::new() };
            g.oval(rx, -o, bt, rx);
            g.arc(rx, cyb, rx, top - cyb, 58.0, 180.0);
            b.c = if ch == '6' { g.c } else { rot(g.c, rx, cap / 2.0) };
            Adv::Fixed(p.fig)
        }
        '7' => {
            let w = p.w(640.0, 620.0);
            b.hst(0.0, w, cap - h / 2.0);
            let hw = b.hw((w, cap), (w * 0.3, 0.0));
            b.ln((w * 0.3, 0.0), (w - hw, cap - h / 2.0), Cut::H, Cut::H);
            Adv::Fixed(p.fig)
        }
        '8' => {
            let w = p.w(640.0, 620.0);
            let ym = cap * 0.55;
            b.oval(w / 2.0, ym - p.th / 2.0, cap + o, w * 0.45);
            b.oval(w / 2.0, -o, ym + p.th / 2.0, w * 0.5);
            Adv::Fixed(p.fig)
        }
        // -------------------------------------------------- punctuation
        '.' => {
            let rr = b.dot_r();
            b.dot(0.0, rr);
            ink(s, s)
        }
        ',' | ';' => {
            let rr = b.dot_r();
            comma(&mut b, 0.0, 0.0);
            if ch == ';' {
                b.dot(0.0, xh - rr);
            }
            ink(s, s)
        }
        ':' => {
            let rr = b.dot_r();
            b.dot(0.0, rr);
            b.dot(0.0, xh - rr);
            ink(s, s)
        }
        '!' => {
            let rr = b.dot_r();
            b.dot(0.0, rr);
            b.vst(0.0, 2.0 * rr + 200.0, cap);
            ink(s, s)
        }
        '\u{A1}' => {
            let rr = b.dot_r();
            b.dot(0.0, xh - rr);
            b.vst(0.0, desc + 60.0, xh - 2.0 * rr - 200.0);
            ink(s, s)
        }
        '?' | '\u{BF}' => {
            let w = p.w(600.0, 600.0);
            let rr = b.dot_r();
            let top = p.top(cap + o);
            let ry = cap * 0.24;
            let cy = top - ry;
            let mut g = B { p, c: Vec::new() };
            g.arc(w / 2.0, cy, w / 2.0, ry, -90.0, 160.0);
            g.vst(w / 2.0, 2.0 * rr + 200.0, cy - ry + p.th / 2.0);
            g.dot(w / 2.0, rr);
            b.c = if ch == '?' { g.c } else { rot(g.c, w / 2.0, (cap + desc + 200.0) / 2.0) };
            ink(r, r)
        }
        '\'' => {
            b.vst(0.0, cap - 460.0, cap);
            ink(s, s)
        }
        '"' => {
            b.vst(0.0, cap - 460.0, cap);
            b.vst(v + 160.0, cap - 460.0, cap);
            ink(s - 20.0, s - 20.0)
        }
        '\u{2018}' | '\u{2019}' | '\u{201C}' | '\u{201D}' | '\u{201A}' | '\u{201E}' => {
            let double = matches!(ch, '\u{201C}' | '\u{201D}' | '\u{201E}');
            let gap = v + 150.0;
            let n = if double { 2 } else { 1 };
            for i in 0..n {
                let x = i as f64 * gap;
                let mut g = B { p, c: Vec::new() };
                comma(&mut g, 0.0, 0.0);
                let cs = match ch {
                    '\u{2018}' | '\u{201C}' => rot(g.c, 0.0, 0.0).into_iter().map(|c| shift(&c, x, cap - 120.0)).collect::<Vec<_>>(),
                    '\u{201A}' | '\u{201E}' => g.c.iter().map(|c| shift(c, x, 0.0)).collect(),
                    _ => g.c.iter().map(|c| shift(c, x, cap - 260.0)).collect(),
                };
                b.c.extend(cs);
            }
            ink(s - 20.0, s - 20.0)
        }
        '-' | '\u{AD}' => {
            b.hst(0.0, p.w(470.0, 600.0), xh * 0.47);
            ink(r, r)
        }
        '\u{2013}' => {
            b.hst(0.0, if p.mono { 900.0 } else { 1024.0 }, xh * 0.47);
            if p.mono { Adv::Fixed(p.adv) } else { ink(0.0, 0.0) }
        }
        '\u{2014}' => {
            b.hst(0.0, if p.mono { 1126.0 } else { 2048.0 }, xh * 0.47);
            if p.mono { Adv::Fixed(p.adv) } else { ink(0.0, 0.0) }
        }
        '_' => {
            b.hst(0.0, if p.mono { 1126.0 } else { 960.0 }, -200.0);
            if p.mono { Adv::Fixed(p.adv) } else { ink(0.0, 0.0) }
        }
        '/' | '\\' | '\u{2044}' => {
            let (y0, y1) = if ch == '\u{2044}' { (-40.0, cap + 40.0) } else { (desc * 0.6, cap + 120.0) };
            let w = (y1 - y0) * 0.36;
            if ch == '\\' {
                b.ln((w, y0), (0.0, y1), Cut::H, Cut::H);
            } else {
                b.ln((0.0, y0), (w, y1), Cut::H, Cut::H);
            }
            ink(d + 30.0, d + 30.0)
        }
        '|' | '\u{A6}' => {
            if ch == '|' {
                b.vst(0.0, desc, asc + 60.0);
            } else {
                b.vst(0.0, desc, cap * 0.38);
                b.vst(0.0, cap * 0.62, asc + 60.0);
            }
            ink(s + 60.0, s + 60.0)
        }
        '(' | ')' => {
            let (y0, y1) = (desc + 40.0, asc + 80.0);
            let ry = (y1 - y0) / 2.0 - p.th / 2.0;
            let rx = 420.0;
            let mut g = B { p, c: Vec::new() };
            g.arc(rx, (y0 + y1) / 2.0, rx, ry, 116.0, 244.0);
            b.c = if ch == '(' { g.c } else { mirror(g.c, 0.0) };
            ink(r + 40.0, r)
        }
        '[' | ']' => {
            let (y0, y1) = (desc + 40.0, asc + 80.0);
            let mut g = B { p, c: Vec::new() };
            g.vst(0.0, y0, y1);
            g.hst(-v / 2.0, 260.0, y1 - h / 2.0);
            g.hst(-v / 2.0, 260.0, y0 + h / 2.0);
            b.c = if ch == '[' { g.c } else { mirror(g.c, 0.0) };
            ink(s, r)
        }
        '{' | '}' => {
            let (y0, y1) = (desc + 40.0, asc + 80.0);
            let cy = (y0 + y1) / 2.0;
            let mut g = B { p, c: Vec::new() };
            let x = 140.0;
            g.vst(x, y0 + 160.0, cy - 120.0);
            g.vst(x, cy + 120.0, y1 - 160.0);
            g.arc(x + 160.0, y1 - 160.0, 160.0, 160.0 - p.th / 2.0, 90.0, 180.0);
            g.arc(x + 160.0, y0 + 160.0, 160.0, 160.0 - p.th / 2.0, 180.0, 270.0);
            g.ln((x, cy + 140.0), (x - 150.0, cy), Cut::H, Cut::V);
            g.ln((x, cy - 140.0), (x - 150.0, cy), Cut::H, Cut::V);
            b.c = if ch == '{' { g.c } else { mirror(g.c, 0.0) };
            ink(r, r)
        }
        '<' | '>' | '\u{2039}' | '\u{203A}' | '\u{AB}' | '\u{BB}' => {
            let small = !matches!(ch, '<' | '>');
            let (w, hh, cy) = if small { (330.0, 300.0, xh * 0.5) } else { (720.0, 360.0, cap * 0.42) };
            let tw = if small { p.dv } else { p.h };
            let n = if matches!(ch, '\u{AB}' | '\u{BB}') { 2 } else { 1 };
            let mut g = B { p, c: Vec::new() };
            for i in 0..n {
                let x = i as f64 * (w * 0.85 + p.dv * 0.5);
                g.ln_w((x + w, cy + hh), (x, cy), tw, Cut::H, Cut::V);
                g.ln_w((x + w, cy - hh), (x, cy), tw, Cut::H, Cut::V);
            }
            let right = matches!(ch, '>' | '\u{203A}' | '\u{BB}');
            b.c = if right { mirror(g.c, 0.0) } else { g.c };
            ink(r, r)
        }
        '=' => {
            let w = 760.0;
            b.hst(0.0, w, cap * 0.42 + 160.0);
            b.hst(0.0, w, cap * 0.42 - 160.0);
            if p.mono { Adv::Fixed(p.adv) } else { Adv::Fixed(p.fig) }
        }
        '+' | '\u{B1}' => {
            let w = 760.0;
            let cy = cap * 0.42 + if ch == '+' { 0.0 } else { 120.0 };
            b.hst(0.0, w, cy);
            b.vst(w / 2.0, cy - w / 2.0 + 40.0, cy + w / 2.0 - 40.0);
            if ch == '\u{B1}' {
                b.hst(0.0, w, cy - w / 2.0 - 60.0);
            }
            Adv::Fixed(p.fig)
        }
        '\u{D7}' => {
            let (cx, cy, k) = (0.0, cap * 0.42, 280.0);
            b.ln_w((cx - k, cy - k), (cx + k, cy + k), p.h, Cut::P, Cut::P);
            b.ln_w((cx - k, cy + k), (cx + k, cy - k), p.h, Cut::P, Cut::P);
            Adv::Fixed(p.fig)
        }
        '\u{F7}' => {
            let w = 760.0;
            let cy = cap * 0.42;
            b.hst(0.0, w, cy);
            b.dot(w / 2.0, cy + 290.0);
            b.dot(w / 2.0, cy - 290.0);
            Adv::Fixed(p.fig)
        }
        '\u{AC}' => {
            let w = 760.0;
            let cy = cap * 0.42 + 60.0;
            b.hst(0.0, w, cy);
            b.vst(w - v / 2.0, cy - 300.0, cy);
            Adv::Fixed(p.fig)
        }
        '*' => {
            let (cy, k) = (cap - 290.0, 250.0);
            for a in [90.0f64, 30.0, 150.0] {
                let (c, sn) = (a.to_radians().cos(), a.to_radians().sin());
                b.ln_w((-k * c, cy - k * sn), (k * c, cy + k * sn), p.h * 0.95, Cut::P, Cut::P);
            }
            ink(r, r)
        }
        '^' => {
            let w = 640.0;
            b.ln((0.0, cap * 0.48), (w / 2.0, cap), Cut::H, Cut::V);
            b.ln((w, cap * 0.48), (w / 2.0, cap), Cut::H, Cut::V);
            ink(r, r)
        }
        '~' => {
            let (cy, rr) = (cap * 0.42, 170.0);
            b.arc_w(-rr, cy, rr, 90.0, 0.0, 165.0, p.th, p.th);
            b.arc_w(rr, cy, rr, 90.0, 180.0, 345.0, p.th, p.th);
            ink(r, r)
        }
        '#' => {
            let w = p.w(860.0, 860.0);
            let t = p.h * 0.9;
            for x in [0.28 * w, 0.62 * w] {
                b.ln_w((x - 90.0, 0.0), (x + 90.0, cap), t, Cut::H, Cut::H);
            }
            b.hst_w(0.0, w, cap * 0.33, t);
            b.hst_w(60.0, w + 60.0, cap * 0.67, t);
            ink(d + 20.0, d + 20.0)
        }
        '%' | '\u{2030}' => {
            let rr = p.w(210.0, 170.0);
            let t = (p.tv * 0.8, p.th * 0.8);
            b.oval_w(rr, cap * 0.55, cap + o, rr, t.0, t.1);
            let x2 = rr * 2.0 + 320.0;
            b.oval_w(x2 + rr, -o, cap * 0.45, rr, t.0, t.1);
            if ch == '\u{2030}' {
                b.oval_w(x2 + 3.0 * rr + 120.0, -o, cap * 0.45, rr, t.0, t.1);
            }
            b.ln((rr * 2.0 - 40.0, 0.0), (x2 + 40.0, cap), Cut::H, Cut::H);
            ink(r, r)
        }
        '&' => {
            let rr = p.w(210.0, 190.0);
            let cx = 300.0;
            b.oval(cx, cap * 0.6, cap + o, rr);
            b.ln((cx - rr * 0.6, cap * 0.62), (cx + 520.0, 0.0), Cut::P, Cut::H);
            let cyl = cap * 0.3;
            b.arc(cx - 20.0, cyl, 300.0, cyl - p.bot(-o), 70.0, 372.0);
            ink(r, d)
        }
        '@' => {
            let rr = 760.0;
            let (cx, cy) = (rr, cap * 0.42);
            let t = (p.tv * 0.8, p.th * 0.8);
            b.arc_w(cx, cy, rr, rr * 0.92, -20.0, 320.0, t.0, t.1);
            b.oval_w(cx - 40.0, cy - 280.0, cy + 280.0, 230.0, t.0, t.1);
            let sx = cx + 190.0 + t.0 / 2.0;
            b.vst_w(sx, cy - 260.0, cy + 280.0, t.0);
            let e = at(cx, cy, rr, rr * 0.92, -20.0);
            b.ln_w((sx, cy - 260.0), e, t.1, Cut::V, Cut::P);
            ink(r, r)
        }
        '$' => {
            let w = p.w(700.0, 680.0);
            s_shape(&mut b, w, cap, 0.0);
            b.vst_w(w / 2.0, -180.0, cap + 180.0, p.v * 0.8);
            Adv::Fixed(p.fig)
        }
        '`' | '\u{B4}' | '\u{A8}' | '\u{AF}' | '\u{B8}' | '\u{2C6}' | '\u{2DC}' => return None,
        // -------------------------------------------------- Latin-1 etc.
        '\u{A2}' => {
            let w = p.w(640.0, 640.0);
            let ry = (xh + 2.0 * o) / 2.0 - p.th / 2.0;
            b.arc(w / 2.0, xh / 2.0, w / 2.0, ry, 48.0, 312.0);
            b.vst_w(w / 2.0, -170.0, xh + 170.0, p.v * 0.8);
            Adv::Fixed(p.fig)
        }
        '\u{A3}' => {
            let w = p.w(700.0, 680.0);
            let rx = 240.0;
            let top = p.top(cap + o);
            let ry = 300.0;
            let x = 160.0;
            b.arc(x + rx, top - ry, rx, ry, 25.0, 180.0);
            b.vst(x, 260.0, top - ry);
            b.ln((x, 280.0), (x - 120.0, h / 2.0), Cut::H, Cut::H);
            b.hst(x - 200.0, w, h / 2.0);
            b.hst(x - 180.0, x + 300.0, cap * 0.46);
            Adv::Fixed(p.fig)
        }
        '\u{A5}' => {
            let w = p.w(900.0, 860.0);
            let yj = cap * 0.46;
            b.ln((0.0, cap), (w / 2.0, yj), Cut::H, Cut::V);
            b.ln((w, cap), (w / 2.0, yj), Cut::H, Cut::V);
            b.vst(w / 2.0, 0.0, yj);
            b.hst(w * 0.2, w * 0.8, yj - 40.0);
            b.hst(w * 0.2, w * 0.8, yj - 300.0);
            Adv::Fixed(p.fig)
        }
        '\u{A4}' => {
            let rr = 260.0;
            let cy = cap * 0.42;
            b.oval_w(0.0, cy - rr - 60.0, cy + rr + 60.0, rr, p.tv * 0.85, p.th * 0.85);
            for a in [45.0f64, 135.0, 225.0, 315.0] {
                let (c, sn) = (a.to_radians().cos(), a.to_radians().sin());
                b.ln_w((c * (rr + 40.0), cy + sn * (rr + 40.0)), (c * (rr + 200.0), cy + sn * (rr + 200.0)), p.h * 0.85, Cut::P, Cut::P);
            }
            Adv::Fixed(p.fig)
        }
        '\u{A7}' => {
            let w = 560.0;
            let rr = 230.0;
            let (top, bot) = (cap + o, desc * 0.5);
            b.arc(w / 2.0, top - p.th / 2.0 - rr, w / 2.0, rr, 30.0, 270.0);
            b.oval(w / 2.0, (top + bot) / 2.0 - rr - p.th / 2.0, (top + bot) / 2.0 + rr + p.th / 2.0, w / 2.0);
            b.arc(w / 2.0, bot + p.th / 2.0 + rr, w / 2.0, rr, -150.0, 90.0);
            ink(r, r)
        }
        '\u{B0}' => {
            b.oval_w(0.0, cap - 420.0, cap + o, 170.0, p.tv * 0.75, p.th * 0.75);
            ink(r, r)
        }
        '\u{B5}' => {
            let w = p.w(650.0, 640.0);
            let (yj, ry) = shoulder(p, w);
            let mut n = B { p, c: Vec::new() };
            n.vst(0.0, 0.0, xh);
            n.vst(w, 0.0, yj);
            n.arc(w / 2.0, yj, w / 2.0, ry, 0.0, 180.0);
            b.c = rot(n.c, w / 2.0, xh / 2.0);
            b.vst(0.0, desc, xh);
            ink(s, s)
        }
        '\u{B6}' => {
            let w = p.w(760.0, 760.0);
            let rr = 280.0;
            b.vst(w * 0.55, desc * 0.6, cap);
            b.vst(w, desc * 0.6, cap);
            b.hst(rr, w + v / 2.0, cap - h / 2.0);
            b.c.push(disc(rr, cap - rr, rr, rr));
            b.c.push(rect(rr, cap - 2.0 * rr, w * 0.55, cap));
            ink(r, s)
        }
        '\u{B7}' => {
            b.dot(0.0, xh * 0.5);
            ink(s, s)
        }
        '\u{2022}' => {
            b.c.push(disc(0.0, xh * 0.5, 250.0, 250.0));
            ink(r + 40.0, r + 40.0)
        }
        '\u{2026}' => {
            let rr = b.dot_r();
            let gap = if p.mono { 340.0 } else { 600.0 };
            for i in 0..3 {
                b.dot(i as f64 * gap, rr);
            }
            if p.mono { Adv::Fixed(p.adv) } else { ink(s, s) }
        }
        '\u{2020}' | '\u{2021}' => {
            b.vst(0.0, desc * 0.7, cap);
            b.hst(-320.0, 320.0, cap * 0.7);
            if ch == '\u{2021}' {
                b.hst(-320.0, 320.0, cap * 0.18);
            }
            ink(r, r)
        }
        '\u{20AC}' => {
            let w = p.w(820.0, 700.0);
            let ry = (cap + 2.0 * o) / 2.0 - p.th / 2.0;
            let cx = w / 2.0 + 120.0;
            b.arc(cx, cap / 2.0, w / 2.0, ry, 50.0, 310.0);
            b.hst(0.0, cx + 120.0, cap * 0.58);
            b.hst(0.0, cx + 60.0, cap * 0.40);
            Adv::Fixed(p.fig)
        }
        '\u{192}' => {
            let rf = 260.0;
            let (yb, yt) = (desc + 260.0, asc - 260.0);
            b.ln((60.0, yb), (300.0, yt), Cut::H, Cut::H);
            b.arc(300.0 + rf, yt, rf, p.top(asc + o) - yt, 72.0, 180.0);
            b.arc(60.0 - rf, yb, rf, yb - p.bot(desc), -108.0, 0.0);
            b.hst(0.0, 560.0, xh - h / 2.0);
            Adv::Fixed(p.fig)
        }
        '\u{D0}' => {
            let w = p.w(920.0, 720.0);
            let ry = cap / 2.0 - p.th / 2.0;
            let rx = (w * 0.58).min(ry * 1.1);
            b.vst(0.0, 0.0, cap);
            b.hst_w(-v / 2.0, w - rx, cap - p.th / 2.0, p.th);
            b.hst_w(-v / 2.0, w - rx, p.th / 2.0, p.th);
            b.arc(w - rx, cap / 2.0, rx, ry, -90.0, 90.0);
            b.hst(-v / 2.0 - 160.0, v / 2.0 + 220.0, cap / 2.0);
            ink(s - 100.0, r)
        }
        '\u{D8}' | '\u{F8}' => {
            let (w, top) = if ch == '\u{D8}' { (p.w(1080.0, 760.0), cap) } else { (p.w(770.0, 720.0), xh) };
            b.oval(w / 2.0, -o, top + o, w / 2.0);
            b.ln((-40.0, -o - 40.0), (w + 40.0, top + o + 40.0), Cut::H, Cut::H);
            ink(r, r)
        }
        '\u{DE}' | '\u{FE}' => {
            let (w, y0, y1, top, bot) =
                if ch == '\u{DE}' { (p.w(780.0, 700.0), cap * 0.2, cap * 0.78, cap, 0.0) } else { (p.w(720.0, 680.0), -o, xh + o, asc, desc) };
            b.vst(0.0, bot, top);
            if ch == '\u{DE}' {
                let ry = (y1 - y0) / 2.0 - p.th / 2.0;
                let rx = ry.min(w * 0.5);
                b.hst_w(-v / 2.0, w - rx, y1 - p.th / 2.0, p.th);
                b.hst_w(-v / 2.0, w - rx, y0 + p.th / 2.0, p.th);
                b.arc(w - rx, (y0 + y1) / 2.0, rx, ry, -90.0, 90.0);
            } else {
                b.oval(w / 2.0, y0, y1, w / 2.0);
            }
            ink(s, r)
        }
        '\u{DF}' => {
            let rr = p.w(290.0, 280.0);
            let top = p.top(asc + o);
            let yt = top - rr;
            b.vst(0.0, 0.0, yt);
            b.arc(rr, yt, rr, rr, 0.0, 180.0);
            let ym = xh * 0.62;
            let ru = (yt - ym) / 2.0;
            b.arc(2.0 * rr - ru, ym + ru, ru, ru, -90.0, 0.0);
            b.vst_w(2.0 * rr, ym + ru, yt, p.tv);
            let rl = (ym - p.bot(-o)) / 2.0;
            b.arc(2.0 * rr - ru, ym - rl, rl * 1.05, rl, -120.0, 90.0);
            ink(s, r)
        }
        '\u{F0}' => {
            let w = p.w(740.0, 700.0);
            let bt = xh * 0.98;
            b.oval(w / 2.0, -o, bt, w / 2.0);
            let (cy, ry) = ((bt - o) / 2.0, asc - 40.0 - (bt - o) / 2.0);
            b.arc(w / 2.0, cy, w / 2.0, ry, 10.0, 100.0);
            b.ln_w((w * 0.2, asc - 300.0), (w * 0.8, asc - 60.0), p.h, Cut::P, Cut::P);
            ink(r, r)
        }
        '\u{2122}' => return None,
        _ => return None,
    };
    Some((b.c, adv))
}

/// An S on a body `w` wide (skeleton) and `ht` high.
fn s_shape(b: &mut B, w: f64, ht: f64, x: f64) {
    let p = b.p;
    let (top, bot) = (p.top(ht + p.ov), p.bot(-p.ov));
    let ym = ht * 0.53;
    let (ru, rl) = ((top - ym) / 2.0, (ym - bot) / 2.0);
    b.arc(x + w / 2.0, ym + ru, w / 2.0 * 0.92, ru, 32.0, 270.0);
    b.arc(x + w / 2.0, ym - rl, w / 2.0, rl, -148.0, 90.0);
}

/// A comma whose head sits at (x, y) on the baseline.
fn comma(b: &mut B, x: f64, y: f64) {
    let p = b.p;
    let w = p.v * 1.12;
    b.c.push(poly(&[(x - w / 2.0, y + w * 1.15), (x + w / 2.0, y + w * 1.15), (x + w / 2.0, y + 20.0), (x - w * 0.25, y - 330.0), (x - w * 0.62, y - 330.0), (x - w / 2.0, y + 10.0)]));
}

/// The accents, drawn centred on x = 0 with their bottom at y = 0 (the
/// cedilla hangs from y = 0).
pub fn accent(name: &str, p: &P) -> Vec<Contour> {
    let mut b = B { p, c: Vec::new() };
    let t = p.dv * 0.9;
    match name {
        "acutecomb" => b.ln_w((-90.0, 0.0), (110.0, 280.0), t, Cut::H, Cut::H),
        "gravecomb" => b.ln_w((90.0, 0.0), (-110.0, 280.0), t, Cut::H, Cut::H),
        "circumflexcomb" => {
            b.ln_w((-230.0, 0.0), (0.0, 260.0), t, Cut::H, Cut::V);
            b.ln_w((230.0, 0.0), (0.0, 260.0), t, Cut::H, Cut::V);
        }
        "caroncomb" => {
            b.ln_w((-230.0, 260.0), (0.0, 0.0), t, Cut::H, Cut::V);
            b.ln_w((230.0, 260.0), (0.0, 0.0), t, Cut::H, Cut::V);
        }
        "tildecomb" => {
            let (rr, ry) = (125.0, 80.0);
            let tt = p.th * 0.95;
            b.arc_w(-rr, ry, rr, ry, 0.0, 165.0, tt, tt);
            b.arc_w(rr, ry, rr, ry, 180.0, 345.0, tt, tt);
            b.c = b.c.iter().map(|c| shift(c, 0.0, 30.0)).collect();
        }
        "dieresiscomb" => {
            let rr = b.dot_r();
            b.dot(-180.0 - p.wx * 0.3, rr);
            b.dot(180.0 + p.wx * 0.3, rr);
        }
        "ringcomb" => b.oval_w(0.0, 0.0, 310.0, 120.0, p.tv * 0.7, p.th * 0.7),
        "macroncomb" => b.hst(-240.0, 240.0, p.h / 2.0),
        "cedillacomb" => {
            b.vst_w(20.0, -150.0, 20.0, p.v * 0.8);
            b.arc_w(-20.0, -250.0, 130.0, 100.0, -150.0, 90.0, p.tv * 0.8, p.th * 0.8);
        }
        _ => panic!("no accent {name}"),
    }
    b.c
}

/// The accents' names.
pub const ACCENTS: &[&str] =
    &["acutecomb", "gravecomb", "circumflexcomb", "caroncomb", "tildecomb", "dieresiscomb", "ringcomb", "macroncomb", "cedillacomb"];

/// Accented letters: (character, base, accent).
pub const ACCENTED: &[(char, char, &str)] = &[
    ('\u{C0}', 'A', "gravecomb"),
    ('\u{C1}', 'A', "acutecomb"),
    ('\u{C2}', 'A', "circumflexcomb"),
    ('\u{C3}', 'A', "tildecomb"),
    ('\u{C4}', 'A', "dieresiscomb"),
    ('\u{C5}', 'A', "ringcomb"),
    ('\u{C7}', 'C', "cedillacomb"),
    ('\u{C8}', 'E', "gravecomb"),
    ('\u{C9}', 'E', "acutecomb"),
    ('\u{CA}', 'E', "circumflexcomb"),
    ('\u{CB}', 'E', "dieresiscomb"),
    ('\u{CC}', 'I', "gravecomb"),
    ('\u{CD}', 'I', "acutecomb"),
    ('\u{CE}', 'I', "circumflexcomb"),
    ('\u{CF}', 'I', "dieresiscomb"),
    ('\u{D1}', 'N', "tildecomb"),
    ('\u{D2}', 'O', "gravecomb"),
    ('\u{D3}', 'O', "acutecomb"),
    ('\u{D4}', 'O', "circumflexcomb"),
    ('\u{D5}', 'O', "tildecomb"),
    ('\u{D6}', 'O', "dieresiscomb"),
    ('\u{D9}', 'U', "gravecomb"),
    ('\u{DA}', 'U', "acutecomb"),
    ('\u{DB}', 'U', "circumflexcomb"),
    ('\u{DC}', 'U', "dieresiscomb"),
    ('\u{DD}', 'Y', "acutecomb"),
    ('\u{E0}', 'a', "gravecomb"),
    ('\u{E1}', 'a', "acutecomb"),
    ('\u{E2}', 'a', "circumflexcomb"),
    ('\u{E3}', 'a', "tildecomb"),
    ('\u{E4}', 'a', "dieresiscomb"),
    ('\u{E5}', 'a', "ringcomb"),
    ('\u{E7}', 'c', "cedillacomb"),
    ('\u{E8}', 'e', "gravecomb"),
    ('\u{E9}', 'e', "acutecomb"),
    ('\u{EA}', 'e', "circumflexcomb"),
    ('\u{EB}', 'e', "dieresiscomb"),
    ('\u{EC}', '\u{131}', "gravecomb"),
    ('\u{ED}', '\u{131}', "acutecomb"),
    ('\u{EE}', '\u{131}', "circumflexcomb"),
    ('\u{EF}', '\u{131}', "dieresiscomb"),
    ('\u{F1}', 'n', "tildecomb"),
    ('\u{F2}', 'o', "gravecomb"),
    ('\u{F3}', 'o', "acutecomb"),
    ('\u{F4}', 'o', "circumflexcomb"),
    ('\u{F5}', 'o', "tildecomb"),
    ('\u{F6}', 'o', "dieresiscomb"),
    ('\u{F9}', 'u', "gravecomb"),
    ('\u{FA}', 'u', "acutecomb"),
    ('\u{FB}', 'u', "circumflexcomb"),
    ('\u{FC}', 'u', "dieresiscomb"),
    ('\u{FD}', 'y', "acutecomb"),
    ('\u{FF}', 'y', "dieresiscomb"),
    ('\u{160}', 'S', "caroncomb"),
    ('\u{161}', 's', "caroncomb"),
    ('\u{17D}', 'Z', "caroncomb"),
    ('\u{17E}', 'z', "caroncomb"),
    ('\u{178}', 'Y', "dieresiscomb"),
];

/// Spacing accents: (character, accent).
pub const SPACING: &[(char, &str)] = &[
    ('`', "gravecomb"),
    ('\u{B4}', "acutecomb"),
    ('\u{A8}', "dieresiscomb"),
    ('\u{AF}', "macroncomb"),
    ('\u{B8}', "cedillacomb"),
    ('\u{2C6}', "circumflexcomb"),
    ('\u{2DC}', "tildecomb"),
];

/// Composites of scaled glyphs: (character, [(component, scale, dx, dy)]),
/// offsets relative to the advance's left edge (in units).
pub fn scaled(p: &P) -> Vec<(char, Vec<(char, f64, f64, f64)>)> {
    let cap = p.ch;
    let k = 0.6;
    let up = cap - cap * k;
    let lo = -10.0;
    let fw = p.fig * k;
    let sup = |c: char| vec![(c, k, 0.0, up)];
    vec![
        ('\u{B9}', sup('1')),
        ('\u{B2}', sup('2')),
        ('\u{B3}', sup('3')),
        ('\u{AA}', vec![('a', k, 0.0, up - 60.0)]),
        ('\u{BA}', vec![('o', k, 0.0, up - 60.0)]),
        ('\u{BC}', vec![('1', 0.5, 0.0, cap * 0.5), ('\u{2044}', 1.0, fw * 0.7, 0.0), ('4', 0.5, fw * 1.3, lo)]),
        ('\u{BD}', vec![('1', 0.5, 0.0, cap * 0.5), ('\u{2044}', 1.0, fw * 0.7, 0.0), ('2', 0.5, fw * 1.3, lo)]),
        ('\u{BE}', vec![('3', 0.5, 0.0, cap * 0.5), ('\u{2044}', 1.0, fw * 0.7, 0.0), ('4', 0.5, fw * 1.3, lo)]),
        ('\u{2122}', vec![('T', 0.5, 0.0, cap * 0.5), ('M', 0.5, p.w(560.0, 520.0) * 1.0, cap * 0.5)]),
        ('\u{A9}', vec![('\u{E000}', 1.0, 0.0, 0.0), ('C', 0.5, 300.0 + p.wx * 0.5, cap * 0.25)]),
        ('\u{AE}', vec![('\u{E000}', 1.0, 0.0, 0.0), ('R', 0.5, 330.0 + p.wx * 0.5, cap * 0.25)]),
    ]
}

/// Letters made of two others (simple glyphs): AE, ae, OE and oe.
pub fn ligatures(ch: char, p: &P) -> Option<(Vec<Contour>, Adv)> {
    if ch == '\u{C6}' {
        // The A's left leg and crossbar, an E whose stem stands at the apex.
        let mut b = B { p, c: Vec::new() };
        let ax = p.w(620.0, 520.0);
        let cap = p.ch;
        let hw = b.hw((0.0, 0.0), (ax, cap));
        b.ln((0.0, 0.0), (ax + p.v / 2.0 - hw, cap), Cut::H, Cut::H);
        b.vst(ax, 0.0, cap);
        b.hst(ax * 0.3, ax, cap * 0.3);
        let w = p.w(560.0, 420.0);
        b.hst(ax - p.v / 2.0, ax + w, cap - p.h / 2.0);
        b.hst(ax, ax + w * 0.92, cap * 0.52);
        b.hst(ax, ax + w, p.h / 2.0);
        return Some((b.c, Adv::Ink(p.sb_d, p.sb_d + 40.0)));
    }
    let (l, rr) = match ch {
        '\u{E6}' => ('a', 'e'),
        '\u{152}' => ('O', 'E'),
        '\u{153}' => ('o', 'e'),
        _ => return None,
    };
    let (mut a, _) = design(l, p)?;
    let (e, _) = design(rr, p)?;
    let xa = a.iter().flatten().fold(f64::MIN, |m, q| m.max(q.x));
    let xe = e.iter().flatten().fold(f64::MAX, |m, q| m.min(q.x));
    // The right letter starts one stroke before the left one's ink ends.
    let overlap = if ch == '\u{152}' { p.v } else { p.tv * 0.9 };
    let dx = xa - xe - overlap;
    a.extend(e.iter().map(|c| shift(c, dx, 0.0)));
    Some((a, Adv::Ink(p.sb_r, p.sb_r)))
}

/// The big ring of (C) and (R).
pub fn big_ring(p: &P) -> Vec<Contour> {
    let mut b = B { p, c: Vec::new() };
    let rr = p.ch / 2.0 + p.ov;
    b.oval_w(rr, -p.ov, p.ch + p.ov, rr - p.th * 0.35, p.tv * 0.65, p.th * 0.65);
    b.c
}

/// The missing glyph: a box.
pub fn notdef(p: &P) -> Vec<Contour> {
    let (w, t) = (760.0, p.v * 0.6);
    vec![rect(0.0, 0.0, w, p.ch), orient(rect(t, t, w - t, p.ch - t), false)]
}

/// Every character a font covers (Op Mono also has the box-drawing
/// characters and block elements).
pub fn charset(mono: bool) -> Vec<char> {
    let mut v: Vec<char> = (0x20u32..0x7F).chain(0xA0..0x100).filter_map(char::from_u32).collect();
    for c in [
        0x131u32, 0x152, 0x153, 0x160, 0x161, 0x178, 0x17D, 0x17E, 0x192, 0x2C6, 0x2DC, 0x2013, 0x2014, 0x2018, 0x2019, 0x201A, 0x201C, 0x201D,
        0x201E, 0x2020, 0x2021, 0x2022, 0x2026, 0x2030, 0x2039, 0x203A, 0x2044, 0x20AC, 0x2122,
    ] {
        v.push(char::from_u32(c).unwrap());
    }
    if mono {
        v.extend(crate::boxes::chars());
    }
    v
}

/// Places a drawing by its advance rule: the contours moved and the
/// advance, both in units.
fn place(cs: Vec<Contour>, a: Adv, p: &P) -> (Vec<Contour>, f64) {
    let pts = || cs.iter().flatten();
    let (x0, x1) = (pts().fold(f64::MAX, |m, q| m.min(q.x)), pts().fold(f64::MIN, |m, q| m.max(q.x)));
    if cs.is_empty() {
        return (cs, match a {
            Adv::Raw(w) | Adv::Fixed(w) => w,
            Adv::Ink(l, r) => l + r,
        });
    }
    if p.mono && !matches!(a, Adv::Raw(_)) && x1 - x0 > p.adv - 80.0 {
        let k = (p.adv - 80.0) / (x1 - x0);
        let cs: Vec<Contour> = cs.iter().map(|c| c.iter().map(|q| Pt { x: x0 + (q.x - x0) * k, y: q.y, on: q.on }).collect()).collect();
        return place(cs, a, p);
    }
    let (dx, adv) = match a {
        Adv::Raw(w) => (0.0, w),
        Adv::Fixed(w) => ((w - (x1 - x0)) / 2.0 - x0, w),
        Adv::Ink(l, r) if p.mono => ((p.adv - (x1 - x0)) / 2.0 - x0, {
            let _ = (l, r);
            p.adv
        }),
        Adv::Ink(l, r) => (l - x0, l + (x1 - x0) + r),
    };
    let adv = if p.mono { p.adv } else { adv };
    (cs.iter().map(|c| shift(c, dx, 0.0)).collect(), adv)
}

/// All the glyphs of a font, in order: .notdef, the characters by code,
/// then the unmapped pieces (accents, the big ring).
pub fn build(p: &P) -> Vec<Glyph> {
    let (nd, nd_adv) = place(notdef(p), Adv::Ink(p.sb_s, p.sb_s), p);
    let mut glyphs = vec![Glyph { name: ".notdef".into(), chars: vec![], adv: nd_adv.round() as u16, body: Body::Simple(nd) }];
    let index = |glyphs: &Vec<Glyph>, name: &str| glyphs.iter().position(|g| g.name == name);
    // Simple glyphs first: designed characters, accents, the big ring.
    for c in charset(p.mono) {
        if let Some((cs, a)) = crate::boxes::design(c, p).or_else(|| design(c, p)).or_else(|| ligatures(c, p)) {
            let (cs, adv) = place(cs, a, p);
            glyphs.push(Glyph { name: format!("u{:04X}", c as u32), chars: vec![c as u32], adv: adv.round() as u16, body: Body::Simple(cs) });
        }
    }
    for name in ACCENTS {
        glyphs.push(Glyph { name: (*name).into(), chars: vec![], adv: 0, body: Body::Simple(accent(name, p)) });
    }
    glyphs.push(Glyph { name: "bigring".into(), chars: vec![], adv: 0, body: Body::Simple(big_ring(p)) });
    // The ink box of a simple glyph.
    let ink = |g: &Glyph| -> (f64, f64, f64, f64) {
        let Body::Simple(cs) = &g.body else { return (0.0, 0.0, 0.0, 0.0) };
        let pts = || cs.iter().flatten();
        (
            pts().fold(f64::MAX, |m, q| m.min(q.x)),
            pts().fold(f64::MAX, |m, q| m.min(q.y)),
            pts().fold(f64::MIN, |m, q| m.max(q.x)),
            pts().fold(f64::MIN, |m, q| m.max(q.y)),
        )
    };
    let by_char = |glyphs: &Vec<Glyph>, c: char| index(glyphs, &format!("u{:04X}", c as u32));
    // Accented letters: the base, and the accent over (or under) its
    // middle.
    for &(c, base, acc) in ACCENTED {
        let bi = by_char(&glyphs, base).unwrap_or_else(|| panic!("no base {base:?}"));
        let ai = index(&glyphs, acc).unwrap();
        let (bx0, _, bx1, _) = ink(&glyphs[bi]);
        let (_, _, _, ay1) = ink(&glyphs[ai]);
        let mut cx = (bx0 + bx1) / 2.0;
        if base == 'a' {
            cx -= 20.0;
        }
        let dy = if acc == "cedillacomb" {
            0.0
        } else if base.is_uppercase() {
            // Lower where a heavy accent would rise past winAscent (1950),
            // which GDI's cell ends at.
            (p.ch + 100.0).min(1940.0 - ay1)
        } else {
            p.xh + 130.0
        };
        let comps = vec![Comp { glyph: bi, dx: 0, dy: 0, scale: None }, Comp { glyph: ai, dx: cx.round() as i16, dy: dy.round() as i16, scale: None }];
        glyphs.push(Glyph { name: format!("u{:04X}", c as u32), chars: vec![c as u32], adv: glyphs[bi].adv, body: Body::Composite(comps) });
    }
    // Spacing accents.
    for &(c, acc) in SPACING {
        let ai = index(&glyphs, acc).unwrap();
        let (x0, _, x1, _) = ink(&glyphs[ai]);
        let adv = if p.mono { p.adv } else { (x1 - x0) + 2.0 * p.sb_r + 60.0 };
        let dy = if acc == "cedillacomb" { 0.0 } else { p.xh + 130.0 };
        let comps = vec![Comp { glyph: ai, dx: (adv / 2.0).round() as i16, dy: dy as i16, scale: None }];
        glyphs.push(Glyph { name: format!("u{:04X}", c as u32), chars: vec![c as u32], adv: adv.round() as u16, body: Body::Composite(comps) });
    }
    // Scaled composites.
    for (c, parts) in scaled(p) {
        let mut comps = Vec::new();
        let mut right: f64 = 0.0;
        for (pc, k, dx, dy) in parts {
            let gi = if pc == '\u{E000}' { index(&glyphs, "bigring").unwrap() } else { by_char(&glyphs, pc).unwrap_or_else(|| panic!("no {pc:?}")) };
            let (x0, _, x1, _) = ink(&glyphs[gi]);
            // Each part's ink starts at dx (after the left side bearing).
            let ox = p.sb_r + dx - x0 * k;
            right = right.max(ox + x1 * k);
            comps.push(Comp { glyph: gi, dx: ox.round() as i16, dy: dy.round() as i16, scale: (k != 1.0).then_some(k) });
        }
        let mut adv = right + p.sb_r;
        if p.mono {
            // Centred in the cell.
            let shift = (p.adv - (right - p.sb_r)) / 2.0 - p.sb_r;
            for comp in &mut comps {
                comp.dx = (f64::from(comp.dx) + shift).round() as i16;
            }
            adv = p.adv;
        }
        glyphs.push(Glyph { name: format!("u{:04X}", c as u32), chars: vec![c as u32], adv: adv.round() as u16, body: Body::Composite(comps) });
    }
    // Order: .notdef, then characters by code, then the unmapped pieces;
    // components are renumbered to match.
    let mut order: Vec<usize> = (1..glyphs.len()).collect();
    order.sort_by_key(|&i| (glyphs[i].chars.is_empty(), glyphs[i].chars.first().copied().unwrap_or(0), i));
    order.insert(0, 0);
    let mut new_index = vec![0usize; glyphs.len()];
    for (new, &old) in order.iter().enumerate() {
        new_index[old] = new;
    }
    let mut out: Vec<Glyph> = order.iter().map(|&i| glyphs[i].clone()).collect();
    for g in &mut out {
        if let Body::Composite(comps) = &mut g.body {
            for c in comps {
                c.glyph = new_index[c.glyph];
            }
        }
    }
    out
}
