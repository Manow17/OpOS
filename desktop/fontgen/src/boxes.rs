//! Op Mono's box-drawing characters (U+2500-U+257F) and block elements
//! (U+2580-U+259F), drawn to fill the whole character cell (the advance
//! by winAscent + winDescent) so that neighbours join.
//!
//! A box-drawing character is up to four arms from the cell's middle to
//! its edges, each light, heavy or double ([`ARMS`], from the characters'
//! Unicode names). Where arms meet, each line of an arm stops so that the
//! lines join without crossing a double line's gap: a line runs on
//! through the middle if the arm opposite continues it, ends on the
//! nearer line of a double arm crossing it, and turns a corner with the
//! farther one when that arm goes one way only.

use crate::glyphs::{Adv, P};
use crate::shape::*;

/// The cell: the advance, and from winDescent below the baseline to
/// winAscent above it.
const BOTTOM: f64 = -500.0;
const TOP: f64 = 1950.0;
const MID_Y: f64 = (TOP + BOTTOM) / 2.0;
/// Light and heavy line weights, and the distance of a double line's two
/// strokes from the middle.
const LIGHT: f64 = 130.0;
const HEAVY: f64 = 290.0;
const GAP: f64 = 200.0;

/// Weights of an arm.
const NONE: u8 = 0;
const H2: u8 = 2;
const D3: u8 = 3;

/// Arms (left, right, up, down) of U+250C..U+254B and U+2550..U+256C, and
/// of the half lines U+2574..U+257F, as digits (0 none, 1 light, 2 heavy,
/// 3 double).
const ARMS: &[(u32, &str)] = &[
    (0x2500, "1100"),
    (0x2501, "2200"),
    (0x2502, "0011"),
    (0x2503, "0022"),
    (0x250C, "0101"),
    (0x250D, "0201"),
    (0x250E, "0102"),
    (0x250F, "0202"),
    (0x2510, "1001"),
    (0x2511, "2001"),
    (0x2512, "1002"),
    (0x2513, "2002"),
    (0x2514, "0110"),
    (0x2515, "0210"),
    (0x2516, "0120"),
    (0x2517, "0220"),
    (0x2518, "1010"),
    (0x2519, "2010"),
    (0x251A, "1020"),
    (0x251B, "2020"),
    (0x251C, "0111"),
    (0x251D, "0211"),
    (0x251E, "0121"),
    (0x251F, "0112"),
    (0x2520, "0122"),
    (0x2521, "0221"),
    (0x2522, "0212"),
    (0x2523, "0222"),
    (0x2524, "1011"),
    (0x2525, "2011"),
    (0x2526, "1021"),
    (0x2527, "1012"),
    (0x2528, "1022"),
    (0x2529, "2021"),
    (0x252A, "2012"),
    (0x252B, "2022"),
    (0x252C, "1101"),
    (0x252D, "2101"),
    (0x252E, "1201"),
    (0x252F, "2201"),
    (0x2530, "1102"),
    (0x2531, "2102"),
    (0x2532, "1202"),
    (0x2533, "2202"),
    (0x2534, "1110"),
    (0x2535, "2110"),
    (0x2536, "1210"),
    (0x2537, "2210"),
    (0x2538, "1120"),
    (0x2539, "2120"),
    (0x253A, "1220"),
    (0x253B, "2220"),
    (0x253C, "1111"),
    (0x253D, "2111"),
    (0x253E, "1211"),
    (0x253F, "2211"),
    (0x2540, "1121"),
    (0x2541, "1112"),
    (0x2542, "1122"),
    (0x2543, "2121"),
    (0x2544, "1221"),
    (0x2545, "2112"),
    (0x2546, "1212"),
    (0x2547, "2221"),
    (0x2548, "2212"),
    (0x2549, "2122"),
    (0x254A, "1222"),
    (0x254B, "2222"),
    (0x2550, "3300"),
    (0x2551, "0033"),
    (0x2552, "0301"),
    (0x2553, "0103"),
    (0x2554, "0303"),
    (0x2555, "3001"),
    (0x2556, "1003"),
    (0x2557, "3003"),
    (0x2558, "0310"),
    (0x2559, "0130"),
    (0x255A, "0330"),
    (0x255B, "3010"),
    (0x255C, "1030"),
    (0x255D, "3030"),
    (0x255E, "0311"),
    (0x255F, "0133"),
    (0x2560, "0333"),
    (0x2561, "3011"),
    (0x2562, "1033"),
    (0x2563, "3033"),
    (0x2564, "3301"),
    (0x2565, "1103"),
    (0x2566, "3303"),
    (0x2567, "3310"),
    (0x2568, "1130"),
    (0x2569, "3330"),
    (0x256A, "3311"),
    (0x256B, "1133"),
    (0x256C, "3333"),
    (0x2574, "1000"),
    (0x2575, "0010"),
    (0x2576, "0100"),
    (0x2577, "0001"),
    (0x2578, "2000"),
    (0x2579, "0020"),
    (0x257A, "0200"),
    (0x257B, "0002"),
    (0x257C, "1200"),
    (0x257D, "0012"),
    (0x257E, "2100"),
    (0x257F, "0021"),
];

/// Dashed lines: (character, horizontal, heavy, dashes).
const DASHES: &[(u32, bool, bool, u32)] = &[
    (0x2504, true, false, 3),
    (0x2505, true, true, 3),
    (0x2506, false, false, 3),
    (0x2507, false, true, 3),
    (0x2508, true, false, 4),
    (0x2509, true, true, 4),
    (0x250A, false, false, 4),
    (0x250B, false, true, 4),
    (0x254C, true, false, 2),
    (0x254D, true, true, 2),
    (0x254E, false, false, 2),
    (0x254F, false, true, 2),
];

fn thick(w: u8) -> f64 {
    match w {
        H2 => HEAVY,
        _ => LIGHT,
    }
}

/// Where an arm's line stops, as a distance from the middle back toward
/// the arm's own edge (negative: past the middle). `o` is the arm
/// opposite, `s` the one on the line's side, `t` the one on the other
/// side (for a single line, `s` and `t` are the two side arms).
fn stop_single(o: u8, s: u8, t: u8) -> f64 {
    if o != NONE {
        0.0
    } else if s == D3 && t == D3 {
        // On the nearer stroke of a double line that runs on.
        GAP
    } else if s == D3 || t == D3 {
        // Round the corner to the farther stroke.
        -(GAP + LIGHT / 2.0)
    } else if s != NONE || t != NONE {
        -(thick(s).max(thick(t)) / 2.0)
    } else {
        0.0
    }
}

fn stop_double(o: u8, s: u8, t: u8) -> f64 {
    match s {
        // The inner corner with the side arm's stroke.
        D3 => GAP - LIGHT / 2.0,
        NONE => {
            if o == D3 {
                0.0
            } else if t == D3 {
                // The outer corner.
                -(GAP + LIGHT / 2.0)
            } else if t != NONE {
                -(thick(t) / 2.0)
            } else {
                0.0
            }
        }
        _ => {
            if o == D3 {
                0.0
            } else {
                -(thick(s) / 2.0)
            }
        }
    }
}

/// The contours of a character drawn from arms (left, right, up, down).
fn arms(p: &P, [l, r, u, d]: [u8; 4]) -> Vec<Contour> {
    let (w, cx, cy) = (p.adv, p.adv / 2.0, MID_Y);
    let mut c = Vec::new();
    // Horizontal arms: (weight, opposite, edge x, sign toward the middle).
    for (a, o, edge, dir) in [(l, r, 0.0, 1.0), (r, l, w, -1.0)] {
        if a == NONE {
            continue;
        }
        // The end of a line stopping `k` short of the middle.
        let end = |k: f64| cx - dir * k;
        if a == D3 {
            // Upper stroke (side: up), lower stroke (side: down).
            for (side, other, y) in [(u, d, cy + GAP), (d, u, cy - GAP)] {
                let x = end(stop_double(o, side, other));
                c.push(rect(edge.min(x), y - LIGHT / 2.0, edge.max(x), y + LIGHT / 2.0));
            }
        } else {
            let x = end(stop_single(o, u, d));
            let t = thick(a) / 2.0;
            c.push(rect(edge.min(x), cy - t, edge.max(x), cy + t));
        }
    }
    for (a, o, edge, dir) in [(u, d, TOP, -1.0), (d, u, BOTTOM, 1.0)] {
        if a == NONE {
            continue;
        }
        let end = |k: f64| cy - dir * k;
        if a == D3 {
            for (side, other, x) in [(l, r, cx - GAP), (r, l, cx + GAP)] {
                let y = end(stop_double(o, side, other));
                c.push(rect(x - LIGHT / 2.0, edge.min(y), x + LIGHT / 2.0, edge.max(y)));
            }
        } else {
            let y = end(stop_single(o, l, r));
            let t = thick(a) / 2.0;
            c.push(rect(cx - t, edge.min(y), cx + t, edge.max(y)));
        }
    }
    c
}

/// A dashed line: `n` dashes, each in its own part of the cell.
fn dashed(p: &P, horizontal: bool, heavy: bool, n: u32) -> Vec<Contour> {
    let t = if heavy { HEAVY } else { LIGHT } / 2.0;
    let (len, mid) = if horizontal { (p.adv, MID_Y) } else { (TOP - BOTTOM, p.adv / 2.0) };
    let step = len / f64::from(n);
    let gap = (step * 0.35).max(LIGHT);
    (0..n)
        .map(|i| {
            let a = f64::from(i) * step + gap / 2.0;
            let b = a + step - gap;
            if horizontal { rect(a, mid - t, b, mid + t) } else { rect(mid - t, BOTTOM + a, mid + t, BOTTOM + b) }
        })
        .collect()
}

/// A rounded corner (U+256D-U+2570) joining the middles of two edges:
/// `right` and `down` say which edges.
fn rounded(p: &P, right: bool, down: bool) -> Vec<Contour> {
    let (cx, cy) = (p.adv / 2.0, MID_Y);
    let rad = cx * 0.85;
    let t = LIGHT / 2.0;
    let sx = if right { 1.0 } else { -1.0 };
    let sy = if down { -1.0 } else { 1.0 };
    // The arc's centre, a radius away from the middle toward both edges;
    // the quarter of it that faces the middle.
    let (ax, ay) = (cx + sx * rad, cy + sy * rad);
    let (lo, hi) = match (right, down) {
        (true, true) => (90.0, 180.0),
        (false, true) => (0.0, 90.0),
        (false, false) => (270.0, 360.0),
        (true, false) => (180.0, 270.0),
    };
    let mut c = vec![arc(ax, ay, rad, rad, lo, hi, LIGHT, LIGHT)];
    // The straight parts out to the edges.
    let ex = if right { p.adv } else { 0.0 };
    c.push(rect(ax.min(ex), cy - t, ax.max(ex), cy + t));
    let ey = if down { BOTTOM } else { TOP };
    c.push(rect(cx - t, ay.min(ey), cx + t, ay.max(ey)));
    c
}

/// The block elements and shades.
fn block(p: &P, ch: u32) -> Vec<Contour> {
    let (w, h) = (p.adv, TOP - BOTTOM);
    let (mx, my) = (w / 2.0, MID_Y);
    let r = |x0: f64, y0: f64, x1: f64, y1: f64| rect(x0, y0, x1, y1);
    let eighth = |k: f64| BOTTOM + h * k / 8.0;
    match ch {
        0x2580 => vec![r(0.0, my, w, TOP)],
        0x2581..=0x2588 => vec![r(0.0, BOTTOM, w, eighth(f64::from(ch - 0x2580)))],
        0x2589..=0x258F => vec![r(0.0, BOTTOM, w * f64::from(0x2590 - ch) / 8.0, TOP)],
        0x2590 => vec![r(mx, BOTTOM, w, TOP)],
        0x2591..=0x2593 => shade(w, ch - 0x2590),
        0x2594 => vec![r(0.0, TOP - h / 8.0, w, TOP)],
        0x2595 => vec![r(w * 7.0 / 8.0, BOTTOM, w, TOP)],
        _ => {
            // Quadrants: upper left, upper right, lower left, lower right.
            let q = match ch {
                0x2596 => [0, 0, 1, 0],
                0x2597 => [0, 0, 0, 1],
                0x2598 => [1, 0, 0, 0],
                0x2599 => [1, 0, 1, 1],
                0x259A => [1, 0, 0, 1],
                0x259B => [1, 1, 1, 0],
                0x259C => [1, 1, 0, 1],
                0x259D => [0, 1, 0, 0],
                0x259E => [0, 1, 1, 0],
                _ => [0, 1, 1, 1],
            };
            let rects = [r(0.0, my, mx, TOP), r(mx, my, w, TOP), r(0.0, BOTTOM, mx, my), r(mx, BOTTOM, w, my)];
            rects.into_iter().zip(q).filter(|(_, on)| *on == 1).map(|(c, _)| c).collect()
        }
    }
}

/// Light, medium and dark shade (`level` 1, 2, 3): a grid of 4 by 8
/// squares, a quarter, half or three quarters of each filled.
fn shade(w: f64, level: u32) -> Vec<Contour> {
    let (cw, ch) = (w / 4.0, (TOP - BOTTOM) / 8.0);
    let mut c = Vec::new();
    for row in 0..8 {
        for col in 0..4 {
            let (x, y) = (f64::from(col) * cw, BOTTOM + f64::from(row) * ch);
            let odd = (row + col) % 2 == 1;
            match (level, odd) {
                (1, false) => c.push(rect(x, y, x + cw / 2.0, y + ch / 2.0)),
                (1, true) => c.push(rect(x + cw / 2.0, y + ch / 2.0, x + cw, y + ch)),
                (2, false) => c.push(rect(x, y, x + cw, y + ch)),
                (3, false) => c.push(rect(x, y, x + cw, y + ch)),
                (3, true) => c.push(rect(x, y, x + cw / 2.0, y + ch)),
                _ => {}
            }
        }
    }
    c
}

/// Op Mono's design of `ch`, if it is one of these.
pub fn design(ch: char, p: &P) -> Option<(Vec<Contour>, Adv)> {
    let code = ch as u32;
    if !p.mono || !(0x2500..=0x259F).contains(&code) {
        return None;
    }
    let cs = if let Some((_, a)) = ARMS.iter().find(|(c, _)| *c == code) {
        let w: Vec<u8> = a.bytes().map(|b| b - b'0').collect();
        arms(p, [w[0], w[1], w[2], w[3]])
    } else if let Some(&(_, horizontal, heavy, n)) = DASHES.iter().find(|(c, ..)| *c == code) {
        dashed(p, horizontal, heavy, n)
    } else {
        match code {
            0x256D => rounded(p, true, true),
            0x256E => rounded(p, false, true),
            0x256F => rounded(p, false, false),
            0x2570 => rounded(p, true, false),
            0x2571..=0x2573 => {
                let mut c = Vec::new();
                let t = LIGHT * 1.2;
                if code != 0x2572 {
                    c.push(stroke((0.0, BOTTOM), (p.adv, TOP), t, Cut::H, Cut::H));
                }
                if code != 0x2571 {
                    c.push(stroke((0.0, TOP), (p.adv, BOTTOM), t, Cut::H, Cut::H));
                }
                c
            }
            _ => block(p, code),
        }
    };
    Some((cs, Adv::Raw(p.adv)))
}

/// The characters drawn here.
pub fn chars() -> impl Iterator<Item = char> {
    (0x2500u32..=0x259F).filter_map(char::from_u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every character of the two blocks has a drawing, inside the cell.
    #[test]
    fn every_box_character_is_drawn_inside_the_cell() {
        let p = P::mono();
        for ch in chars() {
            let (cs, _) = design(ch, &p).unwrap_or_else(|| panic!("{:04X} has no drawing", ch as u32));
            assert!(!cs.is_empty(), "{:04X} is empty", ch as u32);
            for q in cs.iter().flatten() {
                assert!(q.y >= BOTTOM - 0.01 && q.y <= TOP + 0.01, "{:04X} leaves the cell: {q:?}", ch as u32);
            }
        }
    }

    /// Lines reach the edges they point at, so neighbours join.
    #[test]
    fn arms_reach_the_edges() {
        let p = P::mono();
        let reach = |cs: &[Contour], f: &dyn Fn(&Pt) -> bool| cs.iter().flatten().any(f);
        for &(code, a) in ARMS {
            let (cs, _) = design(char::from_u32(code).unwrap(), &p).unwrap();
            let w: Vec<u8> = a.bytes().map(|b| b - b'0').collect();
            assert_eq!(w[0] != 0, reach(&cs, &|q| q.x <= 0.01), "{code:04X} left");
            assert_eq!(w[1] != 0, reach(&cs, &|q| q.x >= p.adv - 0.01), "{code:04X} right");
            assert_eq!(w[2] != 0, reach(&cs, &|q| q.y >= TOP - 0.01), "{code:04X} up");
            assert_eq!(w[3] != 0, reach(&cs, &|q| q.y <= BOTTOM + 0.01), "{code:04X} down");
        }
    }
}
