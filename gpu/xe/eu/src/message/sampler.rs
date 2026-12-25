//! The sampler: a message's parameters to what `opos-texture` samples.

use super::{Message, World};
use crate::state::sampler::sampler;
use crate::state::surface::{Kind, Surface, bits, extent};
use alloc::vec::Vec;
use core::ptr;
use opos_gputypes::{Error, Format, SAMPLER_BYTES, VIEW_BYTES};
use opos_shader::run::{Call, LANES, Lanes, SampleHow};
use opos_texture::HELP;

/// What a parameter of a message is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Is {
    U,
    V,
    R,
    Layer, // of a cube
    Bias,
    Lod,
    Reference,
    Slope(u8), // u, v, r along x, then along y
    OffsetU,
    OffsetV,
    Sample,
    Slice,
    Compressed,
    LeastMip,
}

/// What a message asks.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Ask {
    Sample { lod: bool }, // whether it says its lod
    Load,
    Gather,
    Lod,
    Size,
    Samples,
    Compression,
}

const SLOPES: [Is; 10] = [Is::U, Is::Slope(0), Is::Slope(3), Is::V, Is::Slope(1), Is::Slope(4), Is::R, Is::Slope(2), Is::Slope(5), Is::Layer];

/// A message's kind and its parameters in their order.
fn kind(number: u32) -> Result<(Ask, &'static [Is]), Error> {
    use Is::*;
    let auto = Ask::Sample { lod: false };
    let told = Ask::Sample { lod: true };
    Ok(match number {
        0x00 => (auto, &[U, V, R, Layer, LeastMip]),
        0x01 => (auto, &[Bias, U, V, R, Layer, LeastMip]),
        0x02 => (told, &[Lod, U, V, R, Layer]),
        0x03 => (auto, &[Reference, U, V, R, Layer, LeastMip]),
        0x04 => (auto, &SLOPES),
        0x05 => (auto, &[Reference, Bias, U, V, R, Layer]),
        0x06 => (told, &[Reference, Lod, U, V, R, Layer]),
        0x07 => (Ask::Load, &[U, V, Lod, R]),
        0x08 => (Ask::Gather, &[U, V, R, Layer]),
        0x09 => (Ask::Lod, &[U, V, R, Layer]),
        0x0a => (Ask::Size, &[Lod]),
        0x0b => (Ask::Samples, &[]),
        0x10 => (Ask::Gather, &[Reference, U, V, R, Layer]),
        0x11 => (Ask::Gather, &[U, V, OffsetU, OffsetV, R]),
        0x12 => (Ask::Gather, &[Reference, U, V, OffsetU, OffsetV, R]),
        0x14 => {
            const COMPARED: [Is; 11] = [Reference, SLOPES[0], SLOPES[1], SLOPES[2], SLOPES[3], SLOPES[4], SLOPES[5], SLOPES[6], SLOPES[7], SLOPES[8], SLOPES[9]];
            (auto, &COMPARED)
        }
        0x18 => (told, &[U, V, R, Layer]),
        0x19 => (told, &[Reference, U, V, R, Layer]),
        0x1a => (Ask::Load, &[U, V, R]),
        // The low and the high half; four of them are of 16 bits.
        0x1c => (Ask::Load, &[Sample, Compressed, Compressed, U, V, R, Lod]),
        0x1d => (Ask::Compression, &[U, V, R, Lod]),
        0x1e => (Ask::Load, &[Sample, Compressed, U, V, R, Lod]),
        0x1f => (Ask::Load, &[Slice, U, V, R, Lod]),
        // Pixels killed by a chroma key.
        0x0c => return Err(Error::Unsupported),
        _ => return Err(Error::Invalid("a sampler's message of a reserved kind")),
    })
}

/// The parameters of eight slots.
struct Given {
    values: [Lanes; 16],
    order: Vec<Is>,
}

impl Given {
    fn get(&self, is: Is) -> Option<&Lanes> {
        self.order.iter().position(|o| *o == is).map(|n| &self.values[n])
    }

    /// Zeros where the message ends before it.
    fn or_zero(&self, is: Is) -> Lanes {
        self.get(is).copied().unwrap_or([0; LANES])
    }
}

impl World<'_> {
    pub(super) fn sample(&self, m: &mut Message) -> Result<(), Error> {
        let halves = m.bits(30, 30) == 1;
        let wide = match m.bits(29, 29) << 2 | m.bits(18, 17) {
            1 => 1,
            2 => 2,
            3 if m.bits(16, 12) == 0x1f => {
                m.expect(1, 1)?;
                return Ok(());
            }
            // Parameters of 16 bits, and the messages of video.
            _ => return Err(Error::Unsupported),
        };
        if halves {
            return Err(Error::Unsupported);
        }
        let (ask, order) = kind(m.bits(16, 12))?;
        let head = usize::from(m.header());
        let count = (m.length - head) / wide;
        if m.length < head || count * wide + head != m.length || count > order.len() || count == 0 && !order.is_empty() {
            return Err(Error::Invalid("a sampler's message with a wrong number of parameters"));
        }
        if wide == 2 && (count >= 6 || matches!(m.bits(16, 12), 0x04 | 0x14)) {
            return Err(Error::Invalid("a sampler's message too long for 16 slots"));
        }
        let order = &order[..count];
        if order.contains(&Is::LeastMip) {
            return Err(Error::Unsupported);
        }
        let header: [u32; 8] = if head == 1 { core::array::from_fn(|n| m.word(n)) } else { [0; 8] };
        // Which channels come back, the others left out.
        let answers = m.answers();
        let back = if head == 1 { !bits(header[2], 15, 12) & 15 } else { (1 << (answers / wide)) - 1 };
        if bits(header[2], 23, 23) == 1 || back == 0 || back > 15 || answers != back.count_ones() as usize * wide {
            return Err(Error::Invalid("a sampler's answer with a wrong number of channels"));
        }
        let offset = [8, 4, 0].map(|low| (header[2] << (28 - low)) as i32 >> 28);

        let surface = self.surface(m)?;
        for half in 0..wide {
            let live = m.live >> (8 * half) & 255;
            if live == 0 {
                continue;
            }
            let mut values = [[0; LANES]; 16];
            for (n, to) in values.iter_mut().enumerate().take(count) {
                *to = core::array::from_fn(|slot| m.word((head + n * wide + half) * 8 + slot));
            }
            let given = Given { values, order: order.to_vec() };
            let result = match surface.kind {
                Kind::Null => [[0; LANES]; 4],
                _ => self.look(m, &surface, ask, &given, offset, &header, live)?,
            };
            let channels = (0..4).filter(|c| back >> c & 1 == 1);
            for (n, channel) in channels.enumerate() {
                for slot in (0..LANES).filter(|s| live >> s & 1 == 1) {
                    m.give_word((n * wide + half) * 8 + slot, result[channel][slot]);
                }
            }
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn look(&self, m: &Message, surface: &Surface, ask: Ask, given: &Given, offset: [i32; 3], header: &[u32; 8], live: u32) -> Result<[Lanes; 4], Error> {
        match ask {
            Ask::Size => return size(surface, given, live),
            Ask::Samples => return Ok([[surface.samples; LANES], [0; LANES], [0; LANES], [1; LANES]]),
            // Without a surface beside it no sample shares another's colour:
            // the number itself says nothing, as the messages after it ignore it.
            Ask::Compression => return Ok([[0; LANES]; 4]),
            Ask::Load if surface.kind == Kind::Buffer => return self.element(surface, given, live),
            _ if surface.kind == Kind::Buffer => return Err(Error::Invalid("a buffer is loaded from, not sampled")),
            _ => {}
        }
        let (u, v, r, layer) = (given.or_zero(Is::U), given.or_zero(Is::V), given.or_zero(Is::R), given.or_zero(Is::Layer));
        let zero = [0; LANES];
        let mut at = match surface.kind {
            Kind::D1 => [u, zero, zero, v],
            Kind::D2 => [u, v, zero, r],
            Kind::D3 => [u, v, r, zero],
            _ => [u, v, r, layer],
        };
        if !surface.array && surface.kind != Kind::D3 {
            at[3] = zero;
        }
        let mut out = [[0; LANES]; 4];
        let index = [0; LANES];
        let call = |view: *const u8, samplers: *const u8| Call {
            live,
            helpers: 0,
            killed: 0,
            reserved: 0,
            inputs: ptr::null(),
            outputs: ptr::null_mut(),
            system: ptr::null(),
            root: ptr::null(),
            views: view,
            samplers,
            shared: ptr::null_mut(),
            scratch: ptr::null_mut(),
            ..Call::new(&HELP)
        };

        if ask == Ask::Load {
            if surface.kind == Kind::Cube {
                return Err(Error::Invalid("a cube is sampled, not loaded from"));
            }
            for (to, by) in at.iter_mut().zip(offset) {
                *to = to.map(|x| x.wrapping_add_signed(by));
            }
            let sample = given.get(Is::Sample).or(given.get(Is::Slice));
            if (surface.samples > 1) != sample.is_some() {
                return Err(Error::Invalid("a load of samples and a surface without, or the other way round"));
            }
            let copy = self.textures.get(surface, self.memory)?;
            let lod = given.or_zero(Is::Lod);
            // SAFETY: the view's texels live as long as `copy`; every pointer
            // is to eight lanes, `at` and `out` to four times that.
            unsafe { (HELP.fetch)(&call(copy.view.as_ptr(), ptr::null()), &index, at.as_ptr(), &lod, sample.map_or(ptr::null(), |s| s), live, out.as_mut_ptr()) };
            return Ok(out);
        }

        if surface.samples > 1 {
            return Err(Error::Invalid("samples are loaded, not sampled"));
        }
        let index_of = u64::from(m.bits(11, 8)) * 16;
        let (state, border) = match header[3] {
            0 if !m.header() => (self.bases.dynamic + self.samplers + index_of, self.bases.dynamic),
            to if to & 1 == 1 => (self.bases.bindless_samplers + u64::from(to & !15) + index_of, self.bases.bindless_samplers),
            to => (self.bases.dynamic + u64::from(to & !15) + index_of, self.bases.dynamic),
        };
        let sampler = sampler(&self.memory.words(state), border, self.memory)?;
        let Some(packed) = sampler.packed else { return Ok(out) };
        let mut surface = *surface;
        if sampler.plain {
            surface.format = plain(surface.format);
        }
        let copy = self.textures.get(&surface, self.memory)?;

        // Bias, exact, or six slopes, as `SampleHow::kind` says.
        let mut lod = [[0; LANES]; 6];
        let slopes = given.get(Is::Slope(0)).is_some();
        let how = match ask {
            Ask::Gather => 1,
            Ask::Lod => 2,
            _ if slopes => {
                for (n, to) in lod.iter_mut().enumerate() {
                    *to = given.or_zero(Is::Slope(n as u8));
                }
                if surface.kind == Kind::Cube {
                    on_cube(&mut at, &mut lod);
                }
                3 << 8
            }
            Ask::Sample { lod: true } => {
                lod[0] = given.or_zero(Is::Lod);
                2 << 8
            }
            _ => {
                lod[0] = given.or_zero(Is::Bias);
                1 << 8
            }
        };
        let compare = given.get(Is::Reference).map_or(ptr::null(), |r| r);
        let by_slot = given.get(Is::OffsetU).zip(given.get(Is::OffsetV));
        // Each slot alone where each has an offset of its own.
        let turns = if by_slot.is_some() { LANES } else { 1 };
        for turn in 0..turns {
            let (live, offset) = match by_slot {
                Some((u, v)) => (live & 1 << turn, [u[turn], v[turn], 0].map(|o| (o as i32) << 26 >> 26)),
                None => (live, offset),
            };
            let how = SampleHow { kind: how, channel: bits(header[2], 17, 16), offset, reserved: 0 };
            let call = call(copy.view.as_ptr(), packed.as_ptr());
            // SAFETY: as above; the heaps have the one view and the one
            // sampler that every lane names.
            unsafe { (HELP.sample)(&call, &index, &index, &how, at.as_ptr(), lod.as_ptr(), compare, live, out.as_mut_ptr()) };
        }
        const _: () = assert!(VIEW_BYTES == 64 && SAMPLER_BYTES == 16);
        Ok(out)
    }

    /// Elements of a typed buffer.
    fn element(&self, s: &Surface, given: &Given, live: u32) -> Result<[Lanes; 4], Error> {
        if s.format == Format::Unknown {
            return Err(Error::Invalid("a sampler reads bytes without a format"));
        }
        let at = given.or_zero(Is::U);
        let mut out = [[0; LANES]; 4];
        for slot in (0..LANES).filter(|slot| live >> slot & 1 == 1) {
            let mut bytes = [0; 16];
            let bytes = &mut bytes[..s.bytes() as usize];
            if at[slot] < s.size[0] {
                self.memory.read(s.address([at[slot], 0], 0, 0, 0), bytes);
            }
            let texel = opos_texture::load(s.format, bytes);
            for (to, &from) in out.iter_mut().zip(&s.swizzle) {
                to[slot] = channel(s.format, &texel, from);
            }
        }
        Ok(out)
    }
}

/// A channel as a surface's swizzle names it.
pub(super) fn channel(format: Format, texel: &[u32; 4], from: u8) -> u32 {
    match from {
        0..=3 => texel[from as usize],
        4 => 0,
        _ if opos_texture::kind(format) == opos_texture::Kind::Float => 1f32.to_bits(),
        _ => 1,
    }
}

fn plain(format: Format) -> Format {
    use Format::*;
    match format {
        Rgba8Srgb => Rgba8Unorm,
        Bgra8Srgb => Bgra8Unorm,
        Bgrx8Srgb => Bgrx8Unorm,
        Bc1Srgb => Bc1Unorm,
        Bc2Srgb => Bc2Unorm,
        Bc3Srgb => Bc3Unorm,
        Bc7Srgb => Bc7Unorm,
        _ => format,
    }
}

/// Width, height, depth or layers, and mips. The chip answers wrongly where
/// two of four slots side by side ask for different mips (14H:24).
fn size(s: &Surface, given: &Given, live: u32) -> Result<[Lanes; 4], Error> {
    let lod = given.or_zero(Is::Lod);
    for four in 0..LANES / 4 {
        let mut asked = (4 * four..4 * four + 4).filter(|slot| live >> slot & 1 == 1).map(|slot| lod[slot]);
        if asked.next().is_some_and(|first| asked.any(|l| l != first)) {
            return Err(Error::Invalid("sizes of several mips in four slots"));
        }
    }
    let mut out = [[0; LANES]; 4];
    for slot in 0..LANES {
        let mip = lod[slot];
        let layers = if s.array { if s.kind == Kind::Cube { s.layers / 6 } else { s.layers } } else { 0 };
        let [w, h, d] = s.size.map(|side| extent(side, s.first_mip.saturating_add(mip)));
        let value = match s.kind {
            Kind::Buffer => [s.size[0], 0, 0, 0],
            _ if mip > s.mip => [0, 0, 0, s.mip + 1],
            Kind::D1 => [w, layers, 0, s.mip + 1],
            Kind::D3 => [w, h, d, s.mip + 1],
            _ => [w, h, layers, s.mip + 1],
        };
        for (to, v) in out.iter_mut().zip(value) {
            to[slot] = v;
        }
    }
    Ok(out)
}

/// With slopes a cube's place comes as the place on a face from -1 to 1 and
/// the face's number: makes a direction of it.
fn on_cube(at: &mut [Lanes; 4], slopes: &mut [Lanes; 6]) {
    let direction = |face: u32, u: f32, v: f32, major: f32| match face {
        0 => [major, -v, -u],
        1 => [-major, -v, u],
        2 => [u, major, v],
        3 => [u, -major, -v],
        4 => [u, -v, major],
        _ => [-u, -v, -major],
    };
    for slot in 0..LANES {
        let number = |v: u32| f32::from_bits(v);
        let face = number(at[2][slot]) as u32;
        let place = direction(face, number(at[0][slot]), number(at[1][slot]), 1.0);
        for (to, v) in at.iter_mut().zip(place) {
            to[slot] = v.to_bits();
        }
        for along in slopes.chunks_exact_mut(3) {
            let slope = direction(face, number(along[0][slot]), number(along[1][slot]), 0.0);
            for (to, v) in along.iter_mut().zip(slope) {
                to[slot] = v.to_bits();
            }
        }
    }
}
