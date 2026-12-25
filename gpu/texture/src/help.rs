//! What shaders call for textures, eight lanes at a time.

use crate::format::{blocks, bytes, from_number, had};
use crate::sample::{self, Ask, Footprint};
use crate::sampler::Sampler;
use crate::view::{BUFFER, CUBE, D1, D3, Image, NULL, swizzled};
use core::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use opos_gputypes::shader::AtomicOp;
use opos_gputypes::{Format, SAMPLER_BYTES, VIEW_BYTES};
use opos_shader::run::{Call, Help, LANES, Lanes, SampleHow, SoftView};

/// Every function of [`Help`] about textures. The others stop the program: who
/// runs compute groups puts its own barrier there, who draws its `emit`, `at`
/// and what the targets have in `samples`. `view` and `sampler` are indices into
/// the heaps, lane by lane.
pub static HELP: Help = Help { sample, fetch, write, atomic, size, barrier, samples, ..opos_shader::run::REFUSED };

/// Runs `each` for the lanes in `live` with the lane's view.
///
/// # Safety
/// `call.views` holds the views named.
unsafe fn lanes(call: *const Call, view: *const Lanes, live: u32, mut each: impl FnMut(usize, &mut Image)) {
    let (heap, index) = unsafe { ((*call).views, &*view) };
    let mut last: Option<(u32, Image)> = None;
    for lane in (0..LANES).filter(|lane| live >> lane & 1 != 0) {
        if last.as_ref().is_none_or(|(known, _)| *known != index[lane]) {
            // SAFETY: a heap is an array of views.
            let view = unsafe { heap.add(index[lane] as usize * VIEW_BYTES).cast::<SoftView>().read_unaligned() };
            last = Some((index[lane], Image::new(&view)));
        }
        if let Some((_, image)) = &mut last {
            each(lane, image);
        }
    }
}

/// Four lanes' worth of `from` for one lane.
#[inline]
unsafe fn four(from: *const Lanes, lane: usize) -> [u32; 4] {
    core::array::from_fn(|i| unsafe { (*from.add(i))[lane] })
}

#[inline]
unsafe fn give(out: *mut Lanes, lane: usize, value: [u32; 4]) {
    for (i, v) in value.into_iter().enumerate() {
        unsafe { (*out.add(i))[lane] = v };
    }
}

#[allow(clippy::too_many_arguments)]
unsafe extern "C" fn sample(
    call: *const Call,
    view: *const Lanes,
    sampler: *const Lanes,
    how: *const SampleHow,
    at: *const Lanes,
    lod: *const Lanes,
    compare: *const Lanes,
    live: u32,
    out: *mut Lanes,
) {
    // SAFETY: the caller's pointers are what `Help` says.
    unsafe {
        let how = &*how;
        let samplers = (*call).samplers;
        let mut known: Option<(u32, Sampler)> = None;
        // What the last quad covers, by its first lane, view and sampler.
        let mut covered: Option<((usize, u32, u32), Footprint)> = None;
        lanes(call, view, live, |lane, image| {
            if image.view.dimension <= BUFFER {
                return give(out, lane, [0; 4]);
            }
            let index = (*sampler)[lane];
            let mut sampler = match known {
                Some((last, sampler)) if last == index => sampler,
                _ => {
                    let bytes = samplers.add(index as usize * SAMPLER_BYTES).cast::<[u8; SAMPLER_BYTES]>().read_unaligned();
                    Sampler::unpack(&bytes)
                }
            };
            known = Some((index, sampler));
            let ask = Ask {
                at: four(at, lane).map(f32::from_bits),
                offset: how.offset,
                compare: (!compare.is_null()).then(|| f32::from_bits((*compare)[lane])),
            };
            if how.kind & 255 == 1 {
                return give(out, lane, sample::gather(image, &sampler, &ask, how.channel));
            }
            let number = |i: usize| f32::from_bits((*lod.add(i))[lane]);
            if how.kind >> 10 & 1 != 0 {
                sampler.raise(number(6));
            }
            let place = [ask.at[0], ask.at[1], ask.at[2]];
            // The whole quad takes the slopes from its first lane to the next
            // two; only on a cube does the place matter too.
            let mut quad = |bias: f32| {
                let first = lane & !3;
                let same = (first, (*view)[lane], index);
                if let Some((_, footprint)) = covered.filter(|(of, _)| *of == same && image.view.dimension != CUBE) {
                    return footprint.moved(bias);
                }
                let place = |lane: usize| -> [f32; 3] { core::array::from_fn(|i| f32::from_bits((*at.add(i))[lane])) };
                let (here, right, down) = (place(first), place(first + 1), place(first + 2));
                let right = core::array::from_fn(|i| right[i] - here[i]);
                let down = core::array::from_fn(|i| down[i] - here[i]);
                let footprint = Footprint::of(image, &sampler, place(lane), right, down);
                covered = Some((same, footprint));
                footprint.moved(bias)
            };
            let footprint = match how.kind >> 8 & 3 {
                0 => quad(0.0),
                1 => quad(number(0)),
                2 => Footprint::round(number(0)),
                _ => Footprint::of(image, &sampler, place, [number(0), number(1), number(2)], [number(3), number(4), number(5)]),
            };
            let value = match how.kind & 255 {
                2 => sample::lod_of(image, &sampler, footprint),
                _ => sample::sample(image, &sampler, &ask, footprint),
            };
            give(out, lane, value);
        });
    }
}

unsafe extern "C" fn fetch(
    call: *const Call,
    view: *const Lanes,
    at: *const Lanes,
    lod: *const Lanes,
    sample: *const Lanes,
    live: u32,
    out: *mut Lanes,
) {
    // SAFETY: the caller's pointers are what `Help` says.
    unsafe {
        let or_zero = |from: *const Lanes, lane: usize| if from.is_null() { 0 } else { (*from)[lane] };
        lanes(call, view, live, |lane, image| {
            let (mip, sample) = (or_zero(lod, lane), or_zero(sample, lane));
            let value = match image.find(four(at, lane), mip, sample) {
                Some((at, layer)) => {
                    let texel = image.fetch(at, layer, mip, sample);
                    swizzled(&image.view, image.format, texel)
                }
                None if image.view.dimension == NULL => [0; 4],
                // Alpha is 1 even here where the format has none.
                None => swizzled(&image.view, image.format, had(image.format, [0; 4])),
            };
            give(out, lane, value);
        });
    }
}

unsafe extern "C" fn write(call: *const Call, view: *const Lanes, at: *const Lanes, values: *const Lanes, live: u32) {
    // SAFETY: the caller's pointers are what `Help` says.
    unsafe {
        lanes(call, view, live, |lane, image| {
            if image.view.write == 0 || blocks(image.format) != 1 {
                return;
            }
            if let Some((at, layer)) = image.find(four(at, lane), 0, 0) {
                let to = image.target(at, layer);
                image.put(to, four(values, lane));
            }
        });
    }
}

#[allow(clippy::too_many_arguments)]
unsafe extern "C" fn atomic(
    call: *const Call,
    view: *const Lanes,
    op: u32,
    at: *const Lanes,
    value: *const Lanes,
    compare: *const Lanes,
    live: u32,
    out: *mut Lanes,
) {
    // SAFETY: the caller's pointers are what `Help` says; compute groups run
    // on several threads, so the texel is only touched as an atomic.
    unsafe {
        if op & LONG == 0 {
            texels(call, view, at, value, compare, live, out, |texel, value, compare| {
                change(AtomicU32::from_ptr(texel), op, value, compare)
            });
        } else {
            let (value, compare, out) = (value.cast::<[u64; LANES]>(), compare.cast(), out.cast());
            texels(call, view, at, value, compare, live, out, |texel, value, compare| {
                change_long(AtomicU64::from_ptr(texel), op & !LONG, value, compare)
            });
        }
    }
}

/// In `op` of [`atomic`]: 64 bits.
const LONG: u32 = 256;

/// Runs `change` for the texels as large as a `T` that may be written, with the
/// lane's value and what it compares with, and gives what they were. All others
/// were 0.
///
/// # Safety
/// The pointers are what [`Help`] says.
#[allow(clippy::too_many_arguments)]
#[inline(always)]
unsafe fn texels<T: Copy + Default>(
    call: *const Call,
    view: *const Lanes,
    at: *const Lanes,
    value: *const [T; LANES],
    compare: *const [T; LANES],
    live: u32,
    out: *mut [T; LANES],
    change: impl Fn(*mut T, T, T) -> T,
) {
    // SAFETY: the caller's.
    unsafe {
        lanes(call, view, live, |lane, image| {
            let old = match image.find(four(at, lane), 0, 0) {
                Some((at, layer))
                    if image.view.write != 0 && bytes(image.format) as usize == size_of::<T>() && blocks(image.format) == 1 =>
                {
                    let texel = image.target(at, layer).cast::<T>();
                    let compare = if compare.is_null() { T::default() } else { (*compare)[lane] };
                    // A buffer may start anywhere.
                    if texel.is_aligned() { change(texel, (*value)[lane], compare) } else { T::default() }
                }
                _ => T::default(),
            };
            if !out.is_null() {
                (*out)[lane] = old;
            }
        });
    }
}

macro_rules! change {
    ($name:ident, $atomic:ty, $word:ty, $signed:ty) => {
        /// Changes a word at once and gives what it was.
        fn $name(word: &$atomic, op: u32, value: $word, compare: $word) -> $word {
            const ORDER: Ordering = Ordering::SeqCst;
            let signed = |pick: fn($signed, $signed) -> $signed| {
                word.update(ORDER, ORDER, |old| pick(old as $signed, value as $signed) as $word)
            };
            match op {
                _ if op == AtomicOp::Add as u32 => word.fetch_add(value, ORDER),
                _ if op == AtomicOp::And as u32 => word.fetch_and(value, ORDER),
                _ if op == AtomicOp::Or as u32 => word.fetch_or(value, ORDER),
                _ if op == AtomicOp::Xor as u32 => word.fetch_xor(value, ORDER),
                _ if op == AtomicOp::Min as u32 => signed(<$signed>::min),
                _ if op == AtomicOp::Max as u32 => signed(<$signed>::max),
                _ if op == AtomicOp::MinU as u32 => word.fetch_min(value, ORDER),
                _ if op == AtomicOp::MaxU as u32 => word.fetch_max(value, ORDER),
                _ if op == AtomicOp::Swap as u32 => word.swap(value, ORDER),
                _ if op == AtomicOp::CompareSwap as u32 => {
                    word.compare_exchange(compare, value, ORDER, ORDER).unwrap_or_else(|old| old)
                }
                _ => 0,
            }
        }
    };
}
change!(change, AtomicU32, u32, i32);
change!(change_long, AtomicU64, u64, i64);

/// Width, height, depth or layers (cubes, not faces), mips. A buffer's width
/// is its number of elements. A mip the view lacks has no size.
unsafe extern "C" fn size(call: *const Call, view: *const Lanes, lod: *const Lanes, live: u32, out: *mut Lanes) {
    // SAFETY: the caller's pointers are what `Help` says.
    unsafe {
        lanes(call, view, live, |lane, image| {
            let v = image.view;
            let lod = if lod.is_null() { 0 } else { (*lod)[lane] };
            let value = match v.dimension {
                NULL => [0; 4],
                BUFFER => {
                    let element = match from_number(v.format) {
                        _ if v.stride != 0 => v.stride,
                        Format::Unknown => 1,
                        format => bytes(format),
                    };
                    [v.width / element, 0, 0, 0]
                }
                _ if lod >= v.mips as u32 => [0, 0, 0, v.mips as u32],
                dimension => {
                    let [width, height, depth] = image.size(lod);
                    match dimension {
                        D1 => [width, 1, v.layers, v.mips as u32],
                        D3 => [width, height, depth, v.mips as u32],
                        CUBE => [width, height, v.layers / 6, v.mips as u32],
                        _ => [width, height, v.layers, v.mips as u32],
                    }
                }
            };
            give(out, lane, value);
        });
    }
}

/// The samples of a texel; a null view and a buffer have none, as `pack_view`
/// writes them.
unsafe extern "C" fn samples(call: *const Call, view: *const Lanes, live: u32, out: *mut Lanes) {
    assert!(!view.is_null(), "the samples of the targets without who draws them");
    // SAFETY: the caller's pointers are what `Help` says.
    unsafe { lanes(call, view, live, |lane, image| (*out)[lane] = image.view.samples as u32) }
}

unsafe extern "C" fn barrier(_: *const Call) {
    panic!("a barrier without the threads of a group");
}
