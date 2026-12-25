//! Paths: between BeginPath and EndPath what lines, figures and text would
//! draw is recorded instead, and then filled, stroked, or made a clip region
//! or region.
//!
//! Measured on Windows 11 (GetPath in a mapping of 1/16 pixel; the test is
//! `gdipath.c`):
//!
//! * Points are kept in 1/16 pixel, mapped when they are recorded. A new
//!   figure starts with the first line after BeginPath, MoveToEx, CloseFigure
//!   and after every closed or separate figure (Rectangle, Polyline, text);
//!   LineTo, PolylineTo and PolyBezierTo go on with the last one otherwise.
//! * PatBlt, FillRect, SetPixel and blits are not recorded: they draw.
//! * FillPath closes the figures that are open, draws with the polygon rule
//!   and SetPolyFillMode's mode. What uses a path takes it out of the DC, but
//!   not when it refuses its arguments. SaveDC keeps the path.
//! * Without a finished path everything fails with ERROR_CAN_NOT_COMPLETE.
//!
//! WidenPath gives the pixels a wide pen covers, as rectangles: filled or
//! clipped to, they are what StrokePath draws; GetPath shows other points
//! than Windows, which gives the outline.

use crate::draw::{draw, paint_path};
use crate::obj::mode_of;
use crate::state::*;
use crate::stroke::{pen_shape, wide_region};
use crate::sys::{ERROR_CAN_NOT_COMPLETE, ERROR_INVALID_HANDLE, ERROR_INVALID_PARAMETER, set_error};
use crate::xform::round;
use alloc::vec::Vec;
use opos_gdi::raster::{self, FillMode};
use opos_gdi::region::Op;
use opos_gdi::{Rect, Rgn, curve};

/// A device point in 1/16 pixel.
pub type Fine = (i64, i64);

/// PT_*: what a point of a path is; PT_CLOSEFIGURE is added to a figure's
/// last one.
pub const LINE: u8 = 2;
pub const BEZIER: u8 = 4;
const MOVE: u8 = 6;
const CLOSE: u8 = 1;

/// Figures: each a starting point, then lines and Bézier curves (three
/// points each).
#[derive(Clone, Default)]
pub struct Path {
    points: Vec<Fine>,
    kinds: Vec<u8>,
}

/// One figure made into lines.
pub struct Trail {
    pub points: Vec<Fine>,
    pub closed: bool,
}

impl Path {
    /// One open figure through `pts`.
    pub fn along(pts: &[Fine], kind: u8) -> Path {
        let mut out = Path::default();
        if let [first, rest @ ..] = pts {
            out.start(*first);
            out.go(rest, kind);
        }
        out
    }

    /// Starts a figure at `p`.
    pub fn start(&mut self, p: Fine) {
        self.points.push(p);
        self.kinds.push(MOVE);
    }

    /// Goes on along `pts`: lines, or curves of three points each.
    pub fn go(&mut self, pts: &[Fine], kind: u8) {
        self.points.extend_from_slice(pts);
        self.kinds.resize(self.points.len(), kind);
    }

    /// Closes the last figure.
    pub fn close(&mut self) {
        if let Some(k) = self.kinds.last_mut() {
            *k |= CLOSE;
        }
    }

    /// The path with every figure closed.
    fn shut(mut self) -> Path {
        for i in 0..self.kinds.len() {
            if self.kinds[i] != MOVE && self.kinds.get(i + 1).is_none_or(|&k| k == MOVE) {
                self.kinds[i] |= CLOSE;
            }
        }
        self
    }

    /// A closed figure of lines.
    pub fn polygon(&mut self, pts: &[Fine]) {
        if let [first, rest @ ..] = pts {
            self.start(*first);
            self.go(rest, LINE);
            self.close();
        }
    }

    pub fn append(&mut self, other: &Path) {
        self.points.extend_from_slice(&other.points);
        self.kinds.extend_from_slice(&other.kinds);
    }

    pub fn is_empty(&self) -> bool {
        self.points.is_empty()
    }

    /// Whether it is `size` or more across or down.
    pub fn reaches(&self, size: i64) -> bool {
        let span = |f: fn(&Fine) -> i64| self.points.iter().map(f).max().unwrap_or(0) - self.points.iter().map(f).min().unwrap_or(0);
        span(|p| p.0) >= size || span(|p| p.1) >= size
    }

    /// The same path with every point moved.
    pub fn map(mut self, f: impl Fn(Fine) -> Fine) -> Path {
        for p in &mut self.points {
            *p = f(*p);
        }
        self
    }

    /// The figures made into lines, a closed one without its first point
    /// again at the end.
    pub fn trails(&self) -> Vec<Trail> {
        let mut out = self.figures();
        for t in out.iter_mut().filter(|t| t.closed) {
            if t.points.len() > 1 && t.points.last() == t.points.first() {
                t.points.pop();
            }
        }
        out
    }

    /// The figures made into lines.
    fn figures(&self) -> Vec<Trail> {
        let mut out: Vec<Trail> = Vec::new();
        let mut i = 0;
        while i < self.points.len() {
            let step = if self.kinds[i] & !CLOSE == BEZIER { 3 } else { 1 };
            let pts = &self.points[i..i + step];
            i += step;
            match out.last_mut() {
                Some(t) if self.kinds[i - 1] & !CLOSE != MOVE => {
                    match *pts {
                        [c, d, e] => curve::flatten([t.points[t.points.len() - 1], c, d, e], &mut t.points),
                        _ => t.points.push(pts[0]),
                    }
                    t.closed |= self.kinds[i - 1] & CLOSE != 0;
                }
                _ => out.push(Trail { points: pts.to_vec(), closed: false }),
            }
        }
        out
    }

    /// The path with its curves made into lines.
    fn flat(&self) -> Path {
        let mut out = Path::default();
        for t in self.figures() {
            out.start(t.points[0]);
            out.go(&t.points[1..], LINE);
            if t.closed {
                out.close();
            }
        }
        out
    }
}

/// The pixels inside figures, open ones closed.
pub fn fill_region(trails: &[Trail], mode: FillMode, clip: Option<Rect>) -> Rgn {
    let lists: Vec<&[Fine]> = trails.iter().map(|t| &t.points[..]).collect();
    raster::polygons_in(&lists, mode, clip)
}

/// A DC's path, recorded (between BeginPath and EndPath) or finished.
#[derive(Clone, Default)]
pub struct Recording {
    path: Path,
    done: bool,
    /// Whether the last figure goes on with the next line.
    going: bool,
}

impl Recording {
    /// Lines or curves from the current position: in the last figure, if it
    /// ended there (it did not where the transform has changed since).
    pub fn go_on(&mut self, from: Fine, pts: &[Fine], kind: u8) {
        if !self.going || self.path.points.last() != Some(&from) {
            self.path.start(from);
            self.going = true;
        }
        self.path.go(pts, kind);
    }

    /// Whole figures.
    pub fn add(&mut self, figures: &Path) {
        if !figures.is_empty() {
            self.path.append(figures);
            self.going = false;
        }
    }

    /// The next line starts a new figure.
    pub fn stop(&mut self) {
        self.going = false;
    }
}

impl Attrs {
    /// Whether drawing is recorded instead of done.
    pub fn records(&self) -> bool {
        self.path.as_ref().is_some_and(|r| !r.done)
    }
}

/// Lets `f` add to the path DC `hdc` is recording; false if it records none.
pub fn record_in(g: &mut Gdi, hdc: usize, f: impl FnOnce(&Gdi, &Dc, &mut Recording)) -> bool {
    let Some(mut r) = g.dc_mut(hdc).filter(|dc| dc.a.records()).and_then(|dc| dc.a.path.take()) else { return false };
    if let Some(dc) = g.dc(hdc) {
        f(g, dc, &mut r);
    }
    if let Some(dc) = g.dc_mut(hdc) {
        dc.a.path = Some(r);
    }
    true
}

pub fn record(hdc: usize, f: impl FnOnce(&Gdi, &Dc, &mut Recording)) -> bool {
    with(|g| record_in(g, hdc, f))
}

/// Runs `f` on a DC whose path is recorded (`done` false) or finished; the
/// documented failure if it has none.
fn with_path(hdc: usize, done: bool, f: impl FnOnce(&mut Dc) -> i32) -> i32 {
    with(|g| {
        let Some(dc) = g.dc_mut(hdc) else {
            set_error(ERROR_INVALID_HANDLE);
            return 0;
        };
        if dc.a.path.as_ref().is_none_or(|r| r.done != done) {
            set_error(ERROR_CAN_NOT_COMPLETE);
            return 0;
        }
        f(dc)
    })
}

/// Takes a finished path out of the DC.
fn take(hdc: usize) -> Option<Path> {
    let mut path = None;
    with_path(hdc, true, |dc| {
        path = dc.a.path.take().map(|r| r.path);
        1
    });
    path
}

/// Puts another path in the place of a finished one.
fn replace(hdc: usize, f: impl FnOnce(&Path) -> Path) -> i32 {
    with_path(hdc, true, |dc| {
        if let Some(r) = &mut dc.a.path {
            r.path = f(&r.path);
        }
        1
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn BeginPath(hdc: usize) -> i32 {
    with(|g| {
        let Some(dc) = g.dc_mut(hdc) else {
            set_error(ERROR_INVALID_HANDLE);
            return 0;
        };
        dc.a.path = Some(Recording::default());
        1
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn EndPath(hdc: usize) -> i32 {
    with_path(hdc, false, |dc| {
        if let Some(r) = &mut dc.a.path {
            r.done = true;
        }
        1
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn AbortPath(hdc: usize) -> i32 {
    with(|g| {
        let Some(dc) = g.dc_mut(hdc) else {
            set_error(ERROR_INVALID_HANDLE);
            return 0;
        };
        dc.a.path = None;
        1
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn CloseFigure(hdc: usize) -> i32 {
    with_path(hdc, false, |dc| {
        if let Some(r) = &mut dc.a.path {
            r.path.close();
            r.stop();
        }
        1
    })
}

/// Fills and strokes the path, which closes open figures if it does both;
/// what draws nothing (the screen DC) succeeds.
fn use_up(hdc: usize, fill: bool, outline: bool) -> i32 {
    let Some(path) = take(hdc) else { return 0 };
    let path = if fill && outline { path.shut() } else { path };
    draw(hdc, 0, |g, dc, p| {
        if let Some(p) = p {
            paint_path(g, dc, p, &path, fill.then(|| mode_of(dc.a.fill)), outline);
        }
        1
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn FillPath(hdc: usize) -> i32 {
    use_up(hdc, true, false)
}

#[unsafe(no_mangle)]
pub extern "system" fn StrokePath(hdc: usize) -> i32 {
    use_up(hdc, false, true)
}

#[unsafe(no_mangle)]
pub extern "system" fn StrokeAndFillPath(hdc: usize) -> i32 {
    use_up(hdc, true, true)
}

/// A region of the path's pixels, 0 for an empty path.
#[unsafe(no_mangle)]
pub extern "system" fn PathToRegion(hdc: usize) -> usize {
    let Some(path) = take(hdc) else { return 0 };
    if path.is_empty() {
        return 0;
    }
    let mode = with(|g| g.dc(hdc).map_or(FillMode::Alternate, |dc| mode_of(dc.a.fill)));
    crate::obj::new_region(fill_region(&path.trails(), mode, None))
}

#[unsafe(no_mangle)]
pub extern "system" fn SelectClipPath(hdc: usize, mode: i32) -> i32 {
    if !(1..=5).contains(&mode) && with_path(hdc, true, |_| 1) != 0 {
        set_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    let rgn = PathToRegion(hdc);
    if rgn == 0 {
        return 0;
    }
    let ok = crate::dc::ExtSelectClipRgn(hdc, rgn, mode) != 0;
    crate::obj::DeleteObject(rgn);
    i32::from(ok)
}

#[unsafe(no_mangle)]
pub extern "system" fn FlattenPath(hdc: usize) -> i32 {
    replace(hdc, Path::flat)
}

#[unsafe(no_mangle)]
pub extern "system" fn WidenPath(hdc: usize) -> i32 {
    let Some(pen) = with(|g| g.dc(hdc).map(|dc| pen_shape(g, dc))) else {
        set_error(ERROR_INVALID_HANDLE);
        return 0;
    };
    if pen.cosmetic {
        set_error(ERROR_CAN_NOT_COMPLETE);
        return 0;
    }
    replace(hdc, |path| {
        let area = path.trails().iter().fold(Rgn::empty(), |all, t| Rgn::combine(&all, &wide_region(&t.points, t.closed, &pen, None), Op::Or));
        let mut out = Path::default();
        for r in area.rects() {
            out.polygon(&[(r.left, r.top), (r.right, r.top), (r.right, r.bottom), (r.left, r.bottom)].map(|(x, y)| (16 * i64::from(x), 16 * i64::from(y))));
        }
        out
    })
}

/// # Safety
/// `points` and `kinds` hold `size` POINTs and bytes (nothing for 0).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetPath(hdc: usize, points: *mut (i32, i32), kinds: *mut u8, size: i32) -> i32 {
    let mut count = -1;
    with_path(hdc, true, |dc| {
        let Some(path) = dc.a.path.as_ref().map(|r| &r.path) else { return 0 };
        let n = path.points.len();
        if size == 0 {
            count = n as i32;
            return 1;
        }
        let Some(back) = dc.a.map().inverse().filter(|_| usize::try_from(size).is_ok_and(|s| s >= n)) else {
            set_error(ERROR_INVALID_PARAMETER);
            return 0;
        };
        for (i, (p, k)) in path.points.iter().zip(&path.kinds).enumerate() {
            let (x, y) = back.apply(p.0 as f64 / 16.0, p.1 as f64 / 16.0);
            // SAFETY: the caller's arrays have room for `n`.
            unsafe {
                points.add(i).write_unaligned((round(x), round(y)));
                kinds.add(i).write(*k);
            }
        }
        count = n as i32;
        1
    });
    count
}

/// # Safety
/// `old` is null or a FLOAT.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetMiterLimit(hdc: usize, limit: f32, old: *mut f32) -> i32 {
    with(|g| {
        let Some(dc) = g.dc_mut(hdc) else {
            set_error(ERROR_INVALID_HANDLE);
            return 0;
        };
        // Not a number is refused with it.
        if !(limit >= 1.0) {
            set_error(ERROR_INVALID_PARAMETER);
            return 0;
        }
        let was = core::mem::replace(&mut dc.a.miter, limit);
        if !old.is_null() {
            // SAFETY: the caller's FLOAT.
            unsafe { old.write_unaligned(was) };
        }
        1
    })
}

/// # Safety
/// `limit` is null or a FLOAT.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetMiterLimit(hdc: usize, limit: *mut f32) -> i32 {
    with(|g| {
        let Some(dc) = g.dc(hdc) else {
            set_error(ERROR_INVALID_HANDLE);
            return 0;
        };
        if limit.is_null() {
            return 0;
        }
        // SAFETY: the caller's FLOAT.
        unsafe { limit.write_unaligned(dc.a.miter) };
        1
    })
}
