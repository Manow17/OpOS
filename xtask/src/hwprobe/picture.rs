//! Finds the probe's code in a picture, a screenshot or a photo of the
//! screen from any side, and reads it. The three large squares give a first
//! guess of where each module is; the small ones, found one after another,
//! make it exact.

use super::code;
use super::plane::Plane;
use opos_probe::qr::{self, Layout};

/// A picture's brightness.
pub struct Grey {
    pub width: usize,
    pub height: usize,
    pub light: Vec<u8>,
}

impl Grey {
    /// Every `by` x `by` pixels as one: takes away a screen's own pixels.
    fn smaller(&self, by: usize) -> Grey {
        let (width, height) = (self.width / by, self.height / by);
        let light = (0..width * height)
            .map(|i| {
                let (x, y) = (i % width * by, i / width * by);
                let sum: usize = (0..by).flat_map(|r| &self.light[(y + r) * self.width + x..][..by]).map(|&l| usize::from(l)).sum();
                (sum / (by * by)) as u8
            })
            .collect();
        Grey { width, height, light }
    }

    /// Which pixels are darker than what surrounds them.
    fn dark(&self, around: usize) -> Dark {
        let (w, h) = (self.width, self.height);
        let mut sums = vec![0u64; (w + 1) * (h + 1)];
        for y in 0..h {
            let mut row = 0;
            for x in 0..w {
                row += u64::from(self.light[y * w + x]);
                sums[(y + 1) * (w + 1) + x + 1] = sums[y * (w + 1) + x + 1] + row;
            }
        }
        let mut dark = vec![false; w * h];
        for y in 0..h {
            let (top, bottom) = (y.saturating_sub(around), (y + around + 1).min(h));
            for x in 0..w {
                let (left, right) = (x.saturating_sub(around), (x + around + 1).min(w));
                let at = |x: usize, y: usize| sums[y * (w + 1) + x];
                let sum = at(right, bottom) + at(left, top) - at(left, bottom) - at(right, top);
                dark[y * w + x] = u64::from(self.light[y * w + x]) * ((right - left) * (bottom - top)) as u64 * 20 < sum * 19;
            }
        }
        Dark { width: w, height: h, dark }
    }
}

struct Dark {
    width: usize,
    height: usize,
    dark: Vec<bool>,
}

type Point = (f64, f64);

/// The centre of a large square and the pixels of a module there.
#[derive(Clone, Copy)]
struct Square {
    at: Point,
    module: f64,
    seen: usize,
}

impl Dark {
    fn at(&self, (x, y): Point) -> bool {
        x >= 0.0 && y >= 0.0 && x < self.width as f64 && y < self.height as f64 && self.dark[y as usize * self.width + x as usize]
    }

    /// Dark, light, dark, light, dark in the proportions 1:1:3:1:1, whose
    /// middle has (x, y), on a line through it: the middle and the length.
    fn square_on(&self, from: (usize, usize), step: (usize, usize)) -> Option<(f64, f64)> {
        let (x, y) = (from.0 as i64, from.1 as i64);
        let get = |i: i64| {
            let (x, y) = (x + i * step.0 as i64, y + i * step.1 as i64);
            (x >= 0 && y >= 0 && x < self.width as i64 && y < self.height as i64).then(|| self.dark[y as usize * self.width + x as usize])
        };
        let mut ends = [[0i64; 3]; 2];
        for (side, by) in [-1, 1].into_iter().enumerate() {
            let mut i = by;
            for (n, dark) in [true, false, true].into_iter().enumerate() {
                while get(i) == Some(dark) {
                    i += by;
                }
                ends[side][n] = i.abs();
            }
        }
        let [a, b] = ends;
        proportions([a[2] - a[1], a[1] - a[0], a[0] + b[0] - 1, b[1] - b[0], b[2] - b[1]])?;
        Some(((b[0] - a[0]) as f64 / 2.0, (a[2] + b[2] - 1) as f64))
    }

    /// The large squares, the most certain first.
    fn squares(&self) -> Vec<Square> {
        let mut found: Vec<Square> = Vec::new();
        for y in 0..self.height {
            let row = &self.dark[y * self.width..][..self.width];
            let mut runs: Vec<(usize, i64)> = Vec::new(); // start, length; dark first
            for (x, &dark) in row.iter().enumerate() {
                if dark == (runs.len() % 2 == 1) {
                    if let Some(run) = runs.last_mut() {
                        run.1 += 1;
                    }
                } else {
                    runs.push((x, 1));
                }
            }
            for five in runs.windows(5).step_by(2) {
                if proportions([five[0].1, five[1].1, five[2].1, five[3].1, five[4].1]).is_none() {
                    continue;
                }
                let x = five[2].0 + five[2].1 as usize / 2;
                let Some((down, tall)) = self.square_on((x, y), (0, 1)) else { continue };
                let middle = (y as f64 + down).round() as usize;
                let Some((over, wide)) = self.square_on((x, middle.min(self.height - 1)), (1, 0)) else { continue };
                if tall > 2.0 * wide || wide > 2.0 * tall {
                    continue;
                }
                let new = Square { at: (x as f64 + over + 0.5, y as f64 + down + 0.5), module: (tall + wide) / 14.0, seen: 1 };
                match found.iter_mut().find(|s| distance(s.at, new.at) < 2.0 * s.module) {
                    Some(s) => {
                        let n = s.seen as f64;
                        s.at = ((s.at.0 * n + new.at.0) / (n + 1.0), (s.at.1 * n + new.at.1) / (n + 1.0));
                        s.module = (s.module * n + new.module) / (n + 1.0);
                        s.seen += 1;
                    }
                    None => found.push(new),
                }
            }
        }
        // A true one is seen on the three modules of its middle.
        found.retain(|s| s.seen as f64 >= s.module);
        found.sort_by(|a, b| (b.seen as f64 / b.module).total_cmp(&(a.seen as f64 / a.module)));
        found.truncate(12);
        found
    }
}

fn distance(a: Point, b: Point) -> f64 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

fn proportions(runs: [i64; 5]) -> Option<()> {
    let module = runs.iter().sum::<i64>() as f64 / 7.0;
    let near = |run: i64, modules: f64| (run as f64 - modules * module).abs() < 0.6 * module.max(1.5) * modules.sqrt();
    (module >= 1.0 && runs.iter().zip([1.0, 1.0, 3.0, 1.0, 1.0]).all(|(&r, m)| near(r, m))).then_some(())
}

/// The three squares as corner, right and lower, for each way they could be
/// a code's.
fn corners(squares: &[Square]) -> Vec<[Square; 3]> {
    let mut found = Vec::new();
    for (i, a) in squares.iter().enumerate() {
        for (j, b) in squares.iter().enumerate().skip(i + 1) {
            for (k, c) in squares.iter().enumerate() {
                if k == i || k == j {
                    continue;
                }
                // c is the corner, a and b its neighbours.
                let (one, two) = (distance(c.at, a.at), distance(c.at, b.at));
                let turn = (a.at.0 - c.at.0) * (b.at.1 - c.at.1) - (a.at.1 - c.at.1) * (b.at.0 - c.at.0);
                let sine = turn.abs() / (one * two);
                let sizes = [a.module, b.module, c.module];
                let uneven = sizes.iter().copied().fold(0.0, f64::max) / sizes.iter().copied().fold(f64::MAX, f64::min);
                if one.max(two) > 1.6 * one.min(two) || sine < 0.75 || uneven > 1.6 || one < 12.0 * c.module {
                    continue;
                }
                let wrong = (one / two).ln().abs() + (1.0 - sine) + uneven.ln();
                found.push((wrong, if turn > 0.0 { [*c, *a, *b] } else { [*c, *b, *a] }));
            }
        }
    }
    found.sort_by(|a, b| a.0.total_cmp(&b.0));
    found.into_iter().map(|(_, c)| c).take(8).collect()
}

/// The share of a code's fixed modules that look right.
fn agreement(dark: &Dark, layout: &Layout, plane: &Plane) -> f64 {
    let (mut right, mut all) = (0, 0);
    for (i, wanted) in layout.fixed.iter().enumerate() {
        if let Some(wanted) = wanted {
            let at = plane.at((i % layout.size) as f64 + 0.5, (i / layout.size) as f64 + 0.5);
            right += usize::from(dark.at(at) == *wanted);
            all += 1;
        }
    }
    right as f64 / f64::from(all)
}

/// Finds the small square that should be at `guess`: the shift whose 5 x 5
/// modules look most like one.
fn small_square(dark: &Dark, plane: &Plane, (x, y): Point) -> Option<Point> {
    const REACH: i32 = 10;
    let score = |dx: f64, dy: f64| -> usize {
        let mut right = 0;
        for row in 0..5i32 {
            for column in 0..5i32 {
                let ring = (row - 2).abs().max((column - 2).abs());
                for (sx, sy) in [(-0.2, -0.2), (0.2, -0.2), (-0.2, 0.2), (0.2, 0.2)] {
                    let at = plane.at(x + dx + f64::from(column - 2) + sx, y + dy + f64::from(row - 2) + sy);
                    right += usize::from(dark.at(at) == (ring != 1));
                }
            }
        }
        right
    };
    let mut best = (0, 0.0, 0.0, 0usize); // score, sums of the shifts that have it, their number
    for i in -REACH..=REACH {
        for j in -REACH..=REACH {
            let (dx, dy) = (f64::from(j) * 0.2, f64::from(i) * 0.2);
            let s = score(dx, dy);
            if s > best.0 {
                best = (s, dx, dy, 1);
            } else if s == best.0 {
                best = (s, best.1 + dx, best.2 + dy, best.3 + 1);
            }
        }
    }
    let n = best.3 as f64;
    (best.0 >= 85).then(|| plane.at(x + best.1 / n, y + best.2 / n))
}

/// Reads the code at the three corners as this version.
fn read_at(dark: &Dark, corners: &[Square; 3], version: usize) -> Option<(Vec<u8>, usize)> {
    let layout = Layout::of(version);
    let end = layout.size as f64 - 3.5;
    let [corner, right, lower] = corners.map(|s| s.at);
    let fourth = (right.0 + lower.0 - corner.0, right.1 + lower.1 - corner.1);
    let mut known = vec![((3.5, 3.5), corner), ((end, 3.5), right), ((3.5, end), lower)];
    let mut plane = Plane::through(&[known[0], known[1], known[2], ((end, end), fourth)])?;
    // The small squares, from the ones next to what is known: each makes the
    // guess for the next better.
    let places = qr::alignments(version);
    let last = places.len().saturating_sub(1);
    let mut open: Vec<Point> = Vec::new();
    for (i, &y) in places.iter().enumerate() {
        for (j, &x) in places.iter().enumerate() {
            if !matches!((i, j), (0, 0)) && (i, j) != (0, last) && (i, j) != (last, 0) {
                open.push((x as f64 + 0.5, y as f64 + 0.5));
            }
        }
    }
    while !open.is_empty() {
        let near = |p: &Point| known.iter().map(|(k, _)| distance(*k, *p)).fold(f64::MAX, f64::min);
        let next = (0..open.len()).min_by(|&a, &b| near(&open[a]).total_cmp(&near(&open[b])))?;
        let place = open.swap_remove(next);
        if let Some(at) = small_square(dark, &plane, place) {
            known.push((place, at));
            plane = Plane::through(&known).unwrap_or(plane);
        }
    }
    if agreement(dark, &layout, &plane) < 0.8 {
        return None;
    }
    // What is left between the plane and the squares: a bent screen, a lens.
    let rest: Vec<(Point, Point)> = known
        .iter()
        .map(|&(place, at)| {
            let there = plane.at(place.0, place.1);
            (place, (at.0 - there.0, at.1 - there.1))
        })
        .collect();
    let look = |x: usize, y: usize| {
        let (x, y) = (x as f64 + 0.5, y as f64 + 0.5);
        let (mut dx, mut dy, mut all) = (0.0, 0.0, 0.0);
        for &(place, by) in &rest {
            let weight = 1.0 / (distance(place, (x, y)).powi(2) + 4.0);
            (dx, dy, all) = (dx + by.0 * weight, dy + by.1 * weight, all + weight);
        }
        let votes = [-0.25, 0.0, 0.25].into_iter().flat_map(|v| [-0.25, 0.0, 0.25].map(|u| (u, v)));
        let dark = votes
            .filter(|(u, v)| {
                let at = plane.at(x + u, y + v);
                dark.at((at.0 + dx / all, at.1 + dy / all))
            })
            .count();
        dark >= 5
    };
    code::text(version, look).ok()
}

/// The text of the code in the picture, and how many of its codewords were
/// wrong.
pub fn read(picture: &Grey) -> Result<(Vec<u8>, usize), String> {
    let mut seen = 0;
    for by in 1..=4 {
        let small;
        let picture = if by == 1 {
            picture
        } else {
            small = picture.smaller(by);
            &small
        };
        if picture.width.min(picture.height) < 100 {
            break;
        }
        for part in [12, 24, 48] {
            let dark = picture.dark((picture.width.max(picture.height) / part).max(8));
            let squares = dark.squares();
            seen = seen.max(squares.len());
            for corners in corners(&squares) {
                let module = corners.iter().map(|s| s.module).sum::<f64>() / 3.0;
                let side = (distance(corners[0].at, corners[1].at) + distance(corners[0].at, corners[2].at)) / 2.0 / module + 7.0;
                let guess = ((side - 17.0) / 4.0).round() as i64;
                // A module's size is known to a few hundredths.
                for off in [0, 1, -1, 2, -2, 3, -3, 4, -4] {
                    let version = guess + off;
                    if !(1..=qr::VERSIONS as i64).contains(&version) {
                        continue;
                    }
                    if let Some(read) = read_at(&dark, &corners, version as usize) {
                        return Ok(read);
                    }
                }
            }
        }
    }
    Err(match seen {
        0..=2 => "no code found: its three large squares have to be in the picture, sharp and without a reflection".into(),
        _ => "a code is there, but cannot be read: go closer, hold still, and keep reflections off it".into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use opos_probe::{screen, text};

    pub struct Paper(pub Grey);

    impl screen::Canvas for Paper {
        const CHARACTER: (usize, usize) = (6, 9);

        fn rect(&mut self, x: usize, y: usize, width: usize, height: usize, white: bool) {
            for row in y..y + height {
                self.0.light[row * self.0.width + x..][..width].fill(if white { 255 } else { 0 });
            }
        }

        fn text(&mut self, x: usize, y: usize, scale: usize, text: &str) {
            for (i, c) in text.bytes().enumerate() {
                let x = x + i * 6 * scale;
                self.rect(x, y, usize::from(c % 5 + 1) * scale, usize::from(c % 7 + 1) * scale, true);
            }
        }
    }

    fn page() -> String {
        let lines: String = (0..200u32).map(|i| format!("{:X} {:08X}\n", 0x7_0000 + 4 * i, i.wrapping_mul(0x9E37_79B9))).collect();
        text::pages(&lines)[1].clone()
    }

    fn screenshot(width: usize, height: usize, page: &str) -> Grey {
        let mut paper = Paper(Grey { width, height, light: vec![0; width * height] });
        assert!(screen::draw(&mut paper, (width, height), page, "a key"));
        paper.0
    }

    /// A photo: the screen's corners at `corners` of a picture, blurred by
    /// `blur` pixels, brighter at one side, with a camera's noise.
    fn photo(screen: &Grey, size: (usize, usize), corners: [Point; 4], blur: usize, noise: i32, bend: f64) -> Grey {
        let (w, h) = (screen.width as f64, screen.height as f64);
        let from = [(0.0, 0.0), (w, 0.0), (0.0, h), (w, h)];
        let back = Plane::through(&[0, 1, 2, 3].map(|i| (corners[i], from[i]))).unwrap();
        let mut seed = 7u32;
        let mut light = vec![0i32; size.0 * size.1];
        for y in 0..size.1 {
            for x in 0..size.0 {
                let mut sum = 0;
                for (u, v) in [(0.25, 0.25), (0.75, 0.25), (0.25, 0.75), (0.75, 0.75)] {
                    let (px, py) = (x as f64 + u, y as f64 + v);
                    // A lens that bends straight lines a little.
                    let (cx, cy) = (px / size.0 as f64 - 0.5, py / size.1 as f64 - 0.5);
                    let stretch = 1.0 + bend * (cx * cx + cy * cy);
                    let at = back.at((cx * stretch + 0.5) * size.0 as f64, (cy * stretch + 0.5) * size.1 as f64);
                    let inside = at.0 >= 0.0 && at.1 >= 0.0 && at.0 < w && at.1 < h;
                    sum += if inside { 20 + i32::from(screen.light[at.1 as usize * screen.width + at.0 as usize]) * 3 / 5 } else { 90 };
                }
                seed = seed.wrapping_mul(0x915F_77F5).wrapping_add(0x3C6E_F35F);
                let grain = (seed >> 16) as i32 % (2 * noise + 1) - noise;
                light[y * size.0 + x] = sum / 4 * (70 + 50 * x as i32 / size.0 as i32) / 100 + grain;
            }
        }
        for _ in 0..blur {
            let before = light.clone();
            for y in 1..size.1 - 1 {
                for x in 1..size.0 - 1 {
                    let i = y * size.0 + x;
                    light[i] = (4 * before[i] + 2 * (before[i - 1] + before[i + 1] + before[i - size.0] + before[i + size.0])
                        + before[i - size.0 - 1] + before[i - size.0 + 1] + before[i + size.0 - 1] + before[i + size.0 + 1]) / 16;
                }
            }
        }
        Grey { width: size.0, height: size.1, light: light.iter().map(|&l| l.clamp(0, 255) as u8).collect() }
    }

    #[test]
    fn screenshots_are_read() {
        let page = page();
        for (width, height) in [(1280, 800), (1024, 768), (1920, 1080), (800, 600)] {
            let (read, wrong) = read(&screenshot(width, height, &page)).unwrap();
            assert_eq!((String::from_utf8(read).unwrap(), wrong), (page.clone(), 0), "{width}x{height}");
        }
    }

    #[test]
    fn photos_from_the_side_are_read() {
        let page = page();
        let screen = screenshot(1280, 800, &page);
        let views: [(&str, [Point; 4], usize, i32, f64); 6] = [
            ("straight", [(100.0, 100.0), (1500.0, 100.0), (100.0, 975.0), (1500.0, 975.0)], 1, 6, 0.0),
            ("turned", [(260.0, 60.0), (1540.0, 330.0), (90.0, 860.0), (1370.0, 1130.0)], 1, 10, 0.0),
            ("from the left", [(80.0, 40.0), (1500.0, 210.0), (110.0, 1130.0), (1480.0, 960.0)], 2, 10, 0.0),
            ("from below", [(250.0, 120.0), (1350.0, 150.0), (60.0, 1080.0), (1560.0, 1100.0)], 1, 10, 0.03),
            ("upside down", [(1500.0, 1050.0), (120.0, 1020.0), (1520.0, 150.0), (90.0, 170.0)], 1, 10, 0.0),
            ("a bending lens", [(100.0, 100.0), (1500.0, 130.0), (120.0, 975.0), (1480.0, 1000.0)], 1, 10, 0.06),
        ];
        std::thread::scope(|s| {
            for (what, corners, blur, noise, bend) in views {
                let (screen, page) = (&screen, &page);
                s.spawn(move || {
                    let photo = photo(screen, (1600, 1200), corners, blur, noise, bend);
                    let (read, _) = read(&photo).unwrap_or_else(|e| panic!("{what}: {e}"));
                    assert_eq!(&String::from_utf8(read).unwrap(), page, "{what}");
                });
            }
        });
    }

    #[test]
    fn a_picture_without_a_code_is_no_code() {
        let light = (0..400 * 300u32).map(|i| (i.wrapping_mul(0x9E37_79B9) >> 24) as u8).collect();
        assert!(read(&Grey { width: 400, height: 300, light }).is_err());
        assert!(read(&Grey { width: 400, height: 300, light: vec![0; 400 * 300] }).is_err());
    }
}
