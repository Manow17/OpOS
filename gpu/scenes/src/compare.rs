//! Whether a picture agrees with its reference.
//!
//! A channel may differ by some steps of its format: one, unless the scene
//! says why it needs more. For floats a step is 1/255 of the value, and
//! 1/255 below one. So many pixels as the scene allows may differ by
//! more, but only on an edge of the reference.

use crate::{Case, Tolerance};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use opos_gputypes::{Error, Format};

/// Bytes of a pixel in the formats scenes are drawn in.
pub fn bytes(format: Format) -> Result<u32, Error> {
    match format {
        Format::Rgba8Unorm => Ok(4),
        Format::Rgba32Float | Format::Rgba32Uint => Ok(16),
        _ => Err(Error::Unsupported),
    }
}

/// How many steps lie between two channels.
fn apart(format: Format, a: &[u8], b: &[u8]) -> f64 {
    let word = |b: &[u8]| b.try_into().map_or(0, u32::from_le_bytes);
    match format {
        Format::Rgba32Float => {
            let (a, b) = (f32::from_bits(word(a)), f32::from_bits(word(b)));
            if a == b || a.is_nan() && b.is_nan() {
                return 0.0;
            }
            let steps = f64::from((a - b).abs()) * 255.0 / f64::from(b.abs().max(1.0));
            if steps.is_nan() { f64::INFINITY } else { steps }
        }
        Format::Rgba32Uint => f64::from(word(a).abs_diff(word(b))),
        _ => f64::from(a[0].abs_diff(b[0])),
    }
}

struct Pictures<'a> {
    format: Format,
    size: [usize; 2],
    /// Bytes of a pixel, and of a channel.
    pixel: usize,
    channel: usize,
    got: &'a [u8],
    want: &'a [u8],
}

impl Pictures<'_> {
    fn at<'a>(&self, of: &'a [u8], x: usize, y: usize) -> &'a [u8] {
        &of[(y * self.size[0] + x) * self.pixel..][..self.pixel]
    }

    fn far(&self, a: &[u8], b: &[u8]) -> f64 {
        a.chunks(self.channel).zip(b.chunks(self.channel)).map(|(a, b)| apart(self.format, a, b)).fold(0.0, f64::max)
    }

    /// Whether the reference changes beside this pixel.
    fn edge(&self, x: usize, y: usize, steps: f64) -> bool {
        let here = self.at(self.want, x, y);
        let near = |n: usize, most: usize| n.saturating_sub(1)..(n + 2).min(most);
        near(y, self.size[1]).any(|v| near(x, self.size[0]).any(|u| self.far(self.at(self.want, u, v), here) > steps))
    }
}

/// Nothing, or what is wrong.
pub fn compare(case: &Case, got: &[u8], want: &[u8]) -> Result<(), String> {
    judge(case.format, case.size, &case.tolerance, got, want)
}

fn judge(format: Format, size: [u32; 2], tolerance: &Tolerance, got: &[u8], want: &[u8]) -> Result<(), String> {
    let pixel = bytes(format).map_err(|_| format!("no scene is drawn in {format:?}"))? as usize;
    let size = size.map(|n| n as usize);
    let whole = size[0] * size[1] * pixel;
    if got.len() != whole || want.len() != whole {
        return Err(format!("{} bytes and a reference of {}, not {whole}", got.len(), want.len()));
    }
    let p = Pictures { format, size, pixel, channel: pixel / 4, got, want };
    let steps = f64::from(tolerance.channel);
    let mut over: Vec<(f64, usize, usize, bool)> = Vec::new();
    for (x, y) in (0..size[1]).flat_map(|y| (0..size[0]).map(move |x| (x, y))) {
        let far = p.far(p.at(p.got, x, y), p.at(p.want, x, y));
        if far > steps {
            over.push((far, x, y, p.edge(x, y, steps)));
        }
    }
    let inside = over.iter().filter(|o| !o.3).count();
    if over.len() <= tolerance.pixels as usize && inside == 0 {
        return Ok(());
    }
    let mut said = format!("{} of {} pixels differ by more than {} steps, {inside} of them not on an edge ({} may, on edges)", over.len(), size[0] * size[1], tolerance.channel, tolerance.pixels);
    over.sort_by(|a, b| b.0.total_cmp(&a.0));
    for &(far, x, y, _) in over.iter().take(4) {
        said.push_str(&format!("; ({x}, {y}) by {far:.1}: {} for {}", show(format, p.at(got, x, y)), show(format, p.at(want, x, y))));
    }
    Err(said)
}

fn show(format: Format, pixel: &[u8]) -> String {
    let words = pixel.as_chunks().0.iter().map(|w| u32::from_le_bytes(*w));
    match format {
        Format::Rgba32Float => format!("{:?}", words.map(f32::from_bits).collect::<Vec<_>>()),
        Format::Rgba32Uint => format!("{:x?}", words.collect::<Vec<_>>()),
        _ => format!("{pixel:?}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAIN: Tolerance = Tolerance { channel: 1, pixels: 0, why: "" };

    #[test]
    fn steps_of_a_byte() {
        let want = [10_u8; 4 * 4 * 4];
        let with = |v: u8| {
            let mut got = want;
            got[21] = v;
            judge(Format::Rgba8Unorm, [4, 4], &PLAIN, &got, &want)
        };
        assert!(with(10).is_ok() && with(11).is_ok() && with(9).is_ok());
        assert!(with(12).unwrap_err().contains("(1, 1) by 2.0"), "{:?}", with(12));
        assert!(judge(Format::Rgba8Unorm, [4, 4], &PLAIN, &want[1..], &want).is_err());
    }

    #[test]
    fn steps_of_a_float() {
        let one = |got: f32, want: f32| {
            let all = |v: f32| [v, 0.0, 0.0, 0.0].iter().flat_map(|v: &f32| v.to_le_bytes()).collect::<Vec<u8>>();
            judge(Format::Rgba32Float, [1, 1], &PLAIN, &all(got), &all(want)).is_ok()
        };
        assert!(one(0.0039, 0.0) && !one(0.004, 0.0) && one(1003.9, 1000.0) && !one(1004.0, 1000.0));
        assert!(one(f32::NAN, -f32::NAN) && !one(f32::NAN, 1.0) && !one(1.0, f32::NAN));
        assert!(one(f32::INFINITY, f32::INFINITY) && !one(f32::INFINITY, 1.0) && !one(1.0, f32::INFINITY) && one(-0.0, 0.0));
    }

    #[test]
    fn more_only_on_an_edge() {
        // The left half is dark, the right half light.
        let want: Vec<u8> = (0..64).map(|i| if i / 4 % 4 < 2 { 0 } else { 200 }).collect();
        let some = Tolerance { channel: 1, pixels: 1, why: "a test" };
        let with = |at: &[usize]| {
            let mut got = want.clone();
            at.iter().for_each(|&x| got[4 * x] = 100);
            judge(Format::Rgba8Unorm, [4, 4], &some, &got, &want).is_ok()
        };
        assert!(with(&[]) && with(&[1]) && with(&[2]) && !with(&[0]) && !with(&[3]) && !with(&[1, 5]));
    }
}
