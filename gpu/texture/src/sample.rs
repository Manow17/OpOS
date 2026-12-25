//! Filtering, with WARP's precision: places in 256ths of a texel, rounded
//! down; the way between two mips in 256ths, rounded to the nearest; sixteen
//! or fewer equal samples along the longer side of what a pixel covers.

use crate::cube;
use crate::float::{abs, floor, log2, nearest, sqrt};
use crate::format::{Kind, had, kind};
use crate::sampler::{Sampler, borders};
use crate::view::{CUBE, D1, D2, D3, Image, swizzled};
use opos_gputypes::Format::{self, *};
use opos_gputypes::{Compare, Filter, Wrap};

/// What a pixel covers of a texture, in texels of the view's first mip.
#[derive(Clone, Copy)]
pub(crate) struct Footprint {
    /// Without the sampler's bias; may be below 0 or infinite.
    pub lod: f32,
    /// The longer side's direction, of length 1.
    line: [f32; 2],
    /// How many texels of the mip the longer side has, at least 1.
    ratio: f32,
}

impl Footprint {
    pub fn round(lod: f32) -> Footprint {
        Footprint { lod, line: [0.0; 2], ratio: 1.0 }
    }

    /// Taken from a mip `by` further.
    pub fn moved(self, by: f32) -> Footprint {
        Footprint { lod: self.lod + by, ..self }
    }

    /// From how the place changes over one pixel to the right and one down.
    pub fn of(image: &Image, sampler: &Sampler, at: [f32; 3], right: [f32; 3], down: [f32; 3]) -> Footprint {
        let size = image.size(0).map(|s| s as f32);
        let [a, b] = [right, down].map(|by| match image.view.dimension {
            CUBE => {
                let [x, y] = cube::slope(at, by);
                [x * size[0], y * size[0], 0.0]
            }
            D1 => [by[0] * size[0], 0.0, 0.0],
            D2 => [by[0] * size[0], by[1] * size[1], 0.0],
            _ => [by[0] * size[0], by[1] * size[1], by[2] * size[2]],
        });
        let square = |v: [f32; 3]| v[0] * v[0] + v[1] * v[1] + v[2] * v[2];
        let (aa, bb) = (square(a), square(b));
        let (long, most) = if aa > bb { (a, aa) } else { (b, bb) };
        // Samples along a line: 2, 4, 8 or 16.
        let limit = limit(sampler);
        if limit == 1 || matches!(image.view.dimension, D3 | CUBE) || !(most > 0.0 && most < f32::INFINITY) {
            return Footprint::round(0.5 * log2(most));
        }
        let long_side = sqrt(most);
        let area = abs(a[0] * b[1] - a[1] * b[0]);
        let mut ratio = most / area; // infinite for a line
        let mut short_side = area / long_side;
        if !(ratio <= limit as f32) {
            ratio = limit as f32;
            short_side = long_side / ratio;
        }
        if short_side < 1.0 {
            ratio = (ratio * short_side).max(1.0);
            short_side = 1.0;
        }
        Footprint { lod: log2(short_side), line: [long[0] / long_side, long[1] / long_side], ratio }
    }
}

/// The most samples along a line: the anisotropy down to a power of two.
#[inline]
fn limit(sampler: &Sampler) -> u32 {
    1 << (sampler.anisotropy.max(1).ilog2())
}

/// The mips a footprint falls between and which filter it takes.
struct Levels {
    mip: u32,
    between: u32, // 256ths towards the next
    filter: Filter,
}

/// The mip asked for, within the sampler's limits; maybe beyond the view's last.
#[inline]
fn level(sampler: &Sampler, lod: f32) -> f32 {
    let lod = if lod.is_nan() { 0.0 } else { lod };
    let lod = (lod + sampler.bias).min(sampler.max_lod).max(sampler.min_lod);
    lod.max(0.0)
}

/// The same in 256ths, within the view.
#[inline]
fn held(image: &Image, level: f32) -> u32 {
    nearest(level.min(image.view.mips.max(1) as f32 - 1.0) * 256.0) as u32
}

#[inline]
fn levels(image: &Image, sampler: &Sampler, lod: f32) -> Levels {
    let lod = level(sampler, lod);
    // Smaller than the first mip, though there may be no other.
    let filter = if lod > 0.0 { sampler.min } else { sampler.mag };
    let level = held(image, lod);
    match sampler.mip {
        Filter::Point => Levels { mip: (level + 128) >> 8, between: 0, filter },
        Filter::Linear => Levels { mip: level >> 8, between: level & 255, filter },
    }
}

/// What `CalculateLevelOfDetail` gives: the mip used, and before the limits.
pub(crate) fn lod_of(image: &Image, sampler: &Sampler, footprint: Footprint) -> [u32; 4] {
    let level = held(image, level(sampler, footprint.lod));
    let used = match sampler.mip {
        Filter::Point => ((level + 128) >> 8) as f32,
        Filter::Linear => level as f32 / 256.0,
    };
    [used.to_bits(), (footprint.lod + sampler.bias).to_bits(), 0, 0]
}

/// The nearest layer to `at`, a half to the even one.
#[inline]
fn layer(at: f32, layers: u32) -> u32 {
    nearest(at).clamp(0, layers.max(1) as i32 - 1) as u32
}

/// Where a texel outside is taken from; none for the border.
#[inline(always)]
fn wrap(i: i32, size: u32, wrap: Wrap) -> Option<u32> {
    if (i as u32) < size { Some(i as u32) } else { outside(i, size as i32, wrap) }
}

#[inline(never)]
fn outside(i: i32, n: i32, wrap: Wrap) -> Option<u32> {
    Some(match wrap {
        Wrap::Repeat => i.rem_euclid(n),
        Wrap::Mirror => {
            let i = i.rem_euclid(2 * n);
            if i < n { i } else { 2 * n - 1 - i }
        }
        Wrap::Clamp => i.clamp(0, n - 1),
        Wrap::MirrorOnce => (if i < 0 { -1 - i } else { i }).min(n - 1),
        Wrap::Border => return None,
    } as u32)
}

/// A place along one side in 256ths of a texel.
#[inline]
fn fixed(at: f32, size: u32, wrap: Wrap) -> i32 {
    // Whole turns away first, so that far places keep their precision.
    let at = match wrap {
        Wrap::Repeat => at - floor(at),
        Wrap::Mirror => at - 2.0 * floor(at * 0.5),
        _ => at,
    };
    // Far enough outside is far enough; NaN is 0.
    floor((at * size as f32).clamp(-65536.0, 65536.0) * 256.0) as i32
}

/// The border's colour as the format has it.
fn border(format: Format, color: [f32; 4]) -> [u32; 4] {
    let bits = match format {
        _ if kind(format) != Kind::Float => color.map(|v| v as i32 as u32),
        R32Float | R32FloatX8 | D32Float | R16Float | Rg32Float | Rg16Float | Rgb32Float | R11g11b10Float | Rgb9e5
        | Bc6hUf16 | Bc6hSf16 | Rgba32Float | Rgba16Float => color.map(f32::to_bits),
        R16Snorm | R8Snorm | Rg16Snorm | Rg8Snorm | Rgba16Snorm | Rgba8Snorm | Bc4Snorm | Bc5Snorm => {
            color.map(|v| v.clamp(-1.0, 1.0).to_bits())
        }
        _ => color.map(|v| v.clamp(0.0, 1.0).to_bits()),
    };
    had(format, bits)
}

/// Whether the format's numbers end at 1, so that what is compared with them
/// does too.
fn ends_at_one(format: Format) -> bool {
    matches!(format, R24UnormX8 | D16Unorm | R16Unorm | R8Unorm)
}

#[inline]
fn holds(compare: Compare, a: f32, b: f32) -> bool {
    match compare {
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

/// One lane's question.
pub(crate) struct Ask {
    /// x, y, z and the layer, as `Op::Sample` has them.
    pub at: [f32; 4],
    pub offset: [i32; 3],
    /// What texels are compared with.
    pub compare: Option<f32>,
}

/// An `Ask` with what is the same for all its texels.
struct Look<'a> {
    image: &'a mut Image,
    sampler: &'a Sampler,
    at: [f32; 3],
    layer: u32,
    offset: [i32; 3],
    compare: Option<(Compare, f32)>,
}

impl<'a> Look<'a> {
    fn new(image: &'a mut Image, sampler: &'a Sampler, ask: &Ask) -> Look<'a> {
        let layers = image.view.layers;
        let (at, layer) = match image.view.dimension {
            CUBE => {
                let point = cube::point([ask.at[0], ask.at[1], ask.at[2]]);
                ([point.at[0], point.at[1], 0.0], layer(ask.at[3], layers / 6) * 6 + point.face)
            }
            D3 => ([ask.at[0], ask.at[1], ask.at[2]], 0),
            _ => ([ask.at[0], ask.at[1], 0.0], layer(ask.at[3], layers)),
        };
        let compare = ask.compare.map(|with| {
            let with = if ends_at_one(image.format) { with.clamp(0.0, 1.0) } else { with };
            (sampler.compare.unwrap_or(Compare::Never), with)
        });
        let offset = if image.view.dimension == CUBE { [0; 3] } else { ask.offset };
        Look { image, sampler, at, layer, offset, compare }
    }

    /// Texel `at` of a mip, wherever it lies; none beyond a cube's corner.
    /// Bits of floats, or integers.
    #[inline]
    unsafe fn texel(&mut self, mip: u32, size: [u32; 3], at: [i32; 3]) -> Option<[u32; 4]> {
        if self.image.view.dimension == CUBE {
            let (face, [x, y]) = cube::texel(self.layer % 6, [at[0], at[1]], size[0])?;
            // SAFETY: `cube::texel` stays on its face.
            let bits = unsafe { self.image.texel(mip, [x, y, 0], self.layer - self.layer % 6 + face, 0) };
            return Some(self.compared(bits));
        }
        // SAFETY: each is below the mip's size.
        Some(unsafe { self.wrapped(mip, core::array::from_fn(|i| wrap(at[i], size[i], self.sampler.wrap[i]))) })
    }

    /// The texel at a place that is wrapped already, or the border.
    #[inline(always)]
    unsafe fn wrapped(&mut self, mip: u32, at: [Option<u32>; 3]) -> [u32; 4] {
        let bits = match at {
            // SAFETY: passed on.
            [Some(x), Some(y), Some(z)] => unsafe { self.image.texel(mip, [x, y, z], self.layer, 0) },
            _ => border(self.image.format, borders().get(self.sampler.border)),
        };
        self.compared(bits)
    }

    #[inline(always)]
    fn compared(&self, bits: [u32; 4]) -> [u32; 4] {
        match self.compare {
            Some((compare, with)) => [(holds(compare, with, f32::from_bits(bits[0])) as u32 as f32).to_bits(); 4],
            None => bits,
        }
    }

    /// The first texel each way and the 256ths towards the next.
    #[inline]
    fn corner(&self, size: [u32; 3], moved: [f32; 2], filter: Filter) -> ([i32; 3], [u32; 3]) {
        let sides = match self.image.view.dimension {
            D1 => 1,
            D3 => 3,
            _ => 2,
        };
        let back = if filter == Filter::Linear { 128 } else { 0 };
        let mut first = [0; 3];
        let mut rest = [0; 3];
        for i in 0..sides {
            let wrap = if self.image.view.dimension == CUBE { Wrap::Clamp } else { self.sampler.wrap[i] };
            let at = if i < 2 { self.at[i] + moved[i] / size[i] as f32 } else { self.at[i] };
            let place = fixed(at, size[i], wrap) - back;
            first[i] = (place >> 8) + self.offset[i];
            if self.image.view.dimension == CUBE && filter == Filter::Point {
                // The far edge itself is still the face's.
                first[i] = first[i].min(size[i] as i32 - 1);
            }
            rest[i] = if filter == Filter::Linear { place as u32 & 255 } else { 0 };
        }
        (first, rest)
    }

    /// A mip's filtered value. `moved` is in its texels.
    unsafe fn mixed(&mut self, mip: u32, moved: [f32; 2], filter: Filter) -> [f32; 4] {
        let size = self.image.size(mip);
        let (first, rest) = self.corner(size, moved, filter);
        let mut texels = [[0.0; 4]; 8];
        // Only what has a share is read: these steps along each side.
        let used = |i: usize| (0..3).all(|side| i >> side & 1 == 0 || rest[side] != 0);
        if self.image.view.dimension == CUBE {
            let mut missing = None;
            for i in (0..4).filter(|&i| used(i)) {
                // SAFETY: passed on.
                match unsafe { self.texel(mip, size, [first[0] + (i & 1) as i32, first[1] + (i >> 1) as i32, 0]) } {
                    Some(texel) => texels[i] = texel.map(f32::from_bits),
                    None => missing = Some(i),
                }
            }
            if let Some(missing) = missing {
                // Beyond a corner lies the mean of the three texels around it.
                // One side alone never leaves a face both ways: all are there.
                texels[missing] = mean([1, 2, 3].map(|other| texels[missing ^ other]));
            }
        } else {
            let places: [[Option<u32>; 2]; 3] =
                core::array::from_fn(|i| [0, 1].map(|step| wrap(first[i] + step, size[i], self.sampler.wrap[i])));
            for i in (0..if rest[2] == 0 { 4 } else { 8 }).filter(|&i| used(i)) {
                // SAFETY: each is below the mip's size.
                let texel = unsafe { self.wrapped(mip, core::array::from_fn(|side| places[side][i >> side & 1])) };
                texels[i] = texel.map(f32::from_bits);
            }
        }
        let [t0, t1, t2, t3, t4, t5, t6, t7] = texels;
        let flat = |a, b, c, d| mix(mix(a, b, rest[0]), mix(c, d, rest[0]), rest[1]);
        let front = flat(t0, t1, t2, t3);
        if rest[2] == 0 { front } else { mix(front, flat(t4, t5, t6, t7), rest[2]) }
    }
}

/// `a` with `part` 256ths of the way to `b`, which counts for nothing at 0.
#[inline]
fn mix(a: [f32; 4], b: [f32; 4], part: u32) -> [f32; 4] {
    if part == 0 {
        return a;
    }
    let part = part as f32 / 256.0;
    core::array::from_fn(|i| a[i] + (b[i] - a[i]) * part)
}

fn mean(of: [[f32; 4]; 3]) -> [f32; 4] {
    core::array::from_fn(|i| (of[0][i] + of[1][i] + of[2][i]) * (1.0 / 3.0))
}

/// Samples: filters, mips, anisotropy.
///
/// # Safety
/// The view's memory is valid.
pub(crate) unsafe fn sample(image: &mut Image, sampler: &Sampler, ask: &Ask, footprint: Footprint) -> [u32; 4] {
    if image.view.mips == 0 || image.view.layers == 0 {
        return [0; 4];
    }
    let view = image.view;
    let format = image.format;
    let levels = levels(image, sampler, footprint.lod);
    let whole = image.kind != Kind::Float;
    let anisotropic = limit(sampler) > 1 && !whole;
    let compared = ask.compare.is_some();
    let mut look = Look::new(image, sampler, ask);
    if whole {
        // Integers are not mixed.
        let mip = levels.mip + (levels.between >= 128) as u32;
        let size = look.image.size(mip);
        let (at, _) = look.corner(size, [0.0; 2], Filter::Point);
        // SAFETY: passed on.
        let texel = unsafe { look.texel(mip, size, at) }.unwrap_or([0; 4]);
        return if compared { texel } else { swizzled(&view, format, texel) };
    }
    let filter = if anisotropic { Filter::Linear } else { levels.filter };
    let mut sum = [0.0; 4];
    // SAFETY: passed on; the next mip is there when it has a share.
    let mut both = |moved: [f32; 2]| unsafe {
        let here = look.mixed(levels.mip, moved, filter);
        match levels.between {
            0 => here,
            part => mix(here, look.mixed(levels.mip + 1, moved, filter), part),
        }
    };
    if !anisotropic || footprint.ratio <= 1.0 {
        sum = both([0.0; 2]);
    } else {
        let (count, apart) = match footprint.ratio {
            ratio if ratio <= 2.0 => (2, ratio - 1.0),
            ratio => (limit(sampler), ratio / (limit(sampler) + 1) as f32),
        };
        for i in 0..count {
            let away = (i as f32 - (count - 1) as f32 * 0.5) * apart;
            let one = both(footprint.line.map(|v| v * away));
            (0..4).for_each(|c| sum[c] += one[c] * (1.0 / count as f32));
        }
    }
    let texel = sum.map(f32::to_bits);
    if compared { texel } else { swizzled(&view, format, texel) }
}

/// One channel of the four texels a linear filter would mix, in Direct3D's
/// order: below left, below right, above right, above left.
///
/// # Safety
/// The view's memory is valid.
pub(crate) unsafe fn gather(image: &mut Image, sampler: &Sampler, ask: &Ask, channel: u32) -> [u32; 4] {
    if image.view.mips == 0 || image.view.layers == 0 {
        return [0; 4];
    }
    let (view, format) = (image.view, image.format);
    let compared = ask.compare.is_some();
    let mut look = Look::new(image, sampler, ask);
    let size = look.image.size(0);
    let (first, _) = look.corner(size, [0.0; 2], Filter::Linear);
    let mut texels = [[0, 1], [1, 1], [1, 0], [0, 0]].map(|[x, y]| {
        // SAFETY: passed on.
        unsafe { look.texel(0, size, [first[0] + x, first[1] + y, 0]) }
    });
    if let Some(missing) = texels.iter().position(Option::is_none) {
        let mut others = texels.into_iter().flatten().map(|t| t.map(f32::from_bits));
        let others = [(); 3].map(|()| others.next().unwrap_or_default());
        texels[missing] = Some(mean(others).map(f32::to_bits));
    }
    texels.map(|texel| {
        let texel = texel.unwrap_or([0; 4]);
        if compared { texel[0] } else { swizzled(&view, format, texel)[channel as usize & 3] }
    })
}
