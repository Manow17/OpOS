//! The depth and stencil test: of one sample, or of eight in a row where
//! there is no stencil.

use crate::Plane;
use crate::math::{Four, round64};
use opos_gputypes::{Compare, Depth, Format, StencilFace, StencilOp};

/// The tests of a draw on its depth plane.
#[derive(Clone, Copy)]
pub struct Tester {
    format: Format,
    /// None: every depth passes.
    test: Compare,
    write: bool,
    /// Front, back; none when the stencil is off or the format has none.
    faces: Option<[StencilFace; 2]>,
    read_mask: u8,
    write_mask: u8,
    reference: u8,
}

fn holds<T: PartialOrd>(c: Compare, a: T, b: T) -> bool {
    match c {
        Compare::Never => false,
        Compare::Less => a < b,
        Compare::Equal => a == b,
        Compare::LessEqual => a <= b,
        Compare::Greater => a > b,
        Compare::NotEqual => a != b,
        Compare::GreaterEqual => a >= b,
        Compare::Always => true,
    }
}

fn change(op: StencilOp, old: u8, reference: u8) -> u8 {
    match op {
        StencilOp::Keep => old,
        StencilOp::Zero => 0,
        StencilOp::Replace => reference,
        StencilOp::IncClamp => old.saturating_add(1),
        StencilOp::DecClamp => old.saturating_sub(1),
        StencilOp::Invert => !old,
        StencilOp::IncWrap => old.wrapping_add(1),
        StencilOp::DecWrap => old.wrapping_sub(1),
    }
}

/// A depth between 0 and 1 as a whole number of steps.
#[inline(always)]
fn steps(z: f32, most: f64) -> u32 {
    round64(z.max(0.0).min(1.0) as f64 * most) as u32
}

/// Which of eight pairs hold.
#[inline(always)]
fn hold(c: Compare, a: [Four; 2], b: [f32; 8]) -> u32 {
    let [b0, b1, b2, b3, b4, b5, b6, b7] = b;
    a[0].compare(c, Four::new([b0, b1, b2, b3])) | a[1].compare(c, Four::new([b4, b5, b6, b7])) << 4
}

impl Tester {
    /// None: nothing is tested and nothing written.
    pub fn new(d: &Depth, plane: &Plane, reference: u8) -> Option<Tester> {
        let stencil = d.stencil && matches!(plane.format, Format::D24UnormS8 | Format::D32FloatS8);
        if !matches!(plane.format, Format::D16Unorm | Format::D24UnormS8 | Format::D32Float | Format::D32FloatS8) || d.test.is_none() && !stencil {
            return None;
        }
        Some(Tester {
            format: plane.format,
            test: d.test.unwrap_or(Compare::Always),
            write: d.write && d.test.is_some(),
            faces: stencil.then_some([d.front, d.back]),
            read_mask: d.read_mask,
            write_mask: d.write_mask,
            reference,
        })
    }

    pub fn stencil(&self) -> bool {
        self.faces.is_some()
    }

    pub fn compare(&self) -> Compare {
        self.test
    }

    /// Whether depth `z` would pass now; nothing is written.
    ///
    /// # Safety
    /// `at` is a sample of the plane.
    pub unsafe fn look(&self, at: *const u8, z: f32) -> bool {
        // SAFETY: the caller's promise.
        unsafe {
            match self.format {
                Format::D16Unorm => holds(self.test, steps(z, 65535.0), at.cast::<u16>().read_unaligned() as u32),
                Format::D24UnormS8 => holds(self.test, steps(z, 16777215.0), at.cast::<u32>().read_unaligned() & 0xff_ffff),
                _ => holds(self.test, z, at.cast::<f32>().read_unaligned()),
            }
        }
    }

    /// Tests a sample and writes what the state says.
    ///
    /// # Safety
    /// `at` is a sample of the plane, and no other thread uses it.
    pub unsafe fn test(&self, at: *mut u8, z: f32, front: bool) -> bool {
        // SAFETY: the caller's promise.
        unsafe {
            let depth = self.look(at, z);
            let mut pass = depth;
            if let Some(faces) = &self.faces {
                let face = &faces[!front as usize];
                let place = at.add(if self.format == Format::D24UnormS8 { 3 } else { 4 });
                let old = place.read();
                let stencil = holds(face.test, self.reference & self.read_mask, old & self.read_mask);
                let op = match (stencil, depth) {
                    (false, _) => face.fail,
                    (true, false) => face.depth_fail,
                    (true, true) => face.pass,
                };
                let new = change(op, old, self.reference);
                place.write(old & !self.write_mask | new & self.write_mask);
                pass &= stencil;
            }
            if pass && self.write {
                match self.format {
                    Format::D16Unorm => at.cast::<u16>().write_unaligned(steps(z, 65535.0) as u16),
                    Format::D24UnormS8 => {
                        let word = at.cast::<u32>();
                        word.write_unaligned(word.read_unaligned() & 0xff00_0000 | steps(z, 16777215.0));
                    }
                    _ => at.cast::<f32>().write_unaligned(z),
                }
            }
            pass
        }
    }

    /// Those `lanes` of eight samples, `step` bytes apart, that pass; they are
    /// written if `write` says so. Only without a stencil.
    ///
    /// # Safety
    /// All eight are samples of the plane, and no other thread uses them.
    #[inline]
    pub unsafe fn row(&self, at: *mut u8, step: usize, z: [Four; 2], lanes: u32, write: bool) -> u32 {
        // SAFETY: the caller's promise.
        unsafe {
            let word = |i: usize| at.add(i * step).cast::<u32>();
            let short = |i: usize| at.add(i * step).cast::<u16>();
            let passed = |m: u32| (0..8).filter(move |i| m >> i & 1 != 0);
            let bits = || {
                let [a, b] = z.map(Four::to_bits);
                [a[0], a[1], a[2], a[3], b[0], b[1], b[2], b[3]]
            };
            // Whole steps are small enough to be exact as floats.
            let whole = |new: &[u32; 8]| [Four::new(core::array::from_fn(|i| new[i] as f32)), Four::new(core::array::from_fn(|i| new[i + 4] as f32))];
            let write = write && self.write;
            match self.format {
                Format::D16Unorm => {
                    let new = bits().map(|z| steps(f32::from_bits(z), 65535.0));
                    let m = lanes & hold(self.test, whole(&new), core::array::from_fn(|i| short(i).read_unaligned() as f32));
                    if write {
                        passed(m).for_each(|i| short(i).write_unaligned(new[i] as u16));
                    }
                    m
                }
                Format::D24UnormS8 => {
                    let new = bits().map(|z| steps(f32::from_bits(z), 16777215.0));
                    let m = lanes & hold(self.test, whole(&new), core::array::from_fn(|i| (word(i).read_unaligned() & 0xff_ffff) as f32));
                    if write {
                        passed(m).for_each(|i| word(i).write_unaligned(word(i).read_unaligned() & 0xff00_0000 | new[i]));
                    }
                    m
                }
                _ => {
                    let m = lanes & hold(self.test, z, core::array::from_fn(|i| f32::from_bits(word(i).read_unaligned())));
                    if write {
                        let new = bits();
                        passed(m).for_each(|i| word(i).write_unaligned(new[i]));
                    }
                    m
                }
            }
        }
    }
}
