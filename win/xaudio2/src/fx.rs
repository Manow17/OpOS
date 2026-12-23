//! The effects XAudio2 brings along, as XAPO objects: the volume meter, the
//! reverb and CreateFX's four. What the objects answer (codes, formats,
//! flags, when parameters take effect) was measured on Windows with
//! xaudio2_9.dll, xaudio2_8.dll and XAudio2_7.dll. Where Windows crashes
//! (null pointers, a call before LockForProcess, SetParameters of the
//! meter) they do nothing.

mod echo;
mod eq;
mod formats;
mod limiter;
mod meter;
mod reverb;
#[cfg(test)]
mod tests;

pub use reverb::ReverbLayout;

use crate::abi::{BUFFER_SILENT, BUFFER_VALID, E_INVALIDARG, E_OUTOFMEMORY, IID_XAPO, IID_XAPO_7, IID_XAPO_PARAMETERS, IID_XAPO_PARAMETERS_7, LockParameters, MAX_CHANNELS, MAX_RATE, MIN_RATE, ProcessParameters, Registration, S_OK, WaveFormat, XapoParametersTable, XapoTable};
use alloc::boxed::Box;
use alloc::vec::Vec;
use core::cell::{Cell, UnsafeCell};
use core::ffi::c_void;
use core::mem::offset_of;
use core::sync::atomic::{AtomicU32, Ordering, fence};
use formats::{Channels, E_FORMAT_UNSUPPORTED, RATES, REVERB_RATES, Rules};
use opos_com::{E_POINTER, Face, Guid, Head, Kind, UNKNOWN, guid};
use opos_rtl::math;

const E_NOTIMPL: i32 = 0x8000_4001u32 as i32;

// --------------------------------------------- what the effects share ----

/// The mathematics of an effect, made for a rate and channel counts.
trait Dsp {
    /// Takes a block of parameters, as long as the class says.
    fn set(&mut self, bytes: &[u8]);
    /// Forgets the sound so far.
    fn reset(&mut self);
    /// Processes whole frames; `out` may be `input`. Without `sound` the
    /// input counts as zeros.
    fn run(&mut self, input: &[Cell<f32>], out: &[Cell<f32>], sound: bool, blend: Blend);
}

/// How much of the effect is heard: all, or in the pass after it was
/// switched on or off, a share that changes evenly.
#[derive(Clone, Copy)]
struct Blend {
    share: f32,
    step: f32,
}

impl Blend {
    fn new(before: bool, now: bool, frames: usize) -> Blend {
        let step = if before == now { 0.0 } else { 1.0 / frames as f32 };
        if now { Blend { share: if before { 1.0 } else { 0.0 }, step } } else { Blend { share: 1.0, step: -step } }
    }
    fn mix(&self, past: f32, effect: f32) -> f32 {
        if self.step == 0.0 { effect } else { past + self.share * (effect - past) }
    }
    fn next(&mut self) {
        self.share += self.step;
    }
    /// The same for an effect that turns its own `level` up or down: what
    /// it is at the first of the frames, and what each adds.
    fn ramp(&self, level: f32, frames: usize) -> (f32, f32) {
        let step = if self.step == 0.0 { 0.0 } else { (level / frames as f32).copysign(self.step) };
        (self.share * level, step)
    }
}

/// Keeps denormals (slow) and NaNs (for ever) out of an effect's memory.
fn settle(x: f32) -> f32 {
    if x.abs() >= f32::MIN_POSITIVE { x } else { 0.0 }
}

fn sqrt(x: f32) -> f32 {
    math::sqrt(f64::from(x)).0 as f32
}

/// `x` within a range; NaN is its lower end.
fn within(x: f32, low: f32, high: f32) -> f32 {
    x.max(low).min(high)
}

fn uint(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

fn float(bytes: &[u8], at: usize) -> f32 {
    f32::from_bits(uint(bytes, at))
}

// -------------------------------------------------------- the classes ----

#[derive(Clone, Copy, PartialEq, Eq)]
enum Effect {
    Meter,
    Reverb(ReverbLayout),
    Equalizer,
    Limiter,
    Room,
    Echo,
}

struct Class {
    effect: Effect,
    clsid: Guid,
    name: &'static str,
    /// XAPO_FLAG_*: what must be the same for input and output, in place.
    flags: u32,
    rules: Rules,
    /// Which interfaces it has.
    kind: &'static Kind,
}

const SAME: Rules = Rules { channels: Channels::Same, rates: RATES, surround: 0x60F };
const SAME_7: Rules = Rules { surround: 0x3F, ..SAME };
const REVERB: Rules = Rules { channels: Channels::Spread { wide: true }, ..SAME };
/// Everything must match, and it works in place only.
const IN_PLACE: u32 = 0x3F;

static METER: Class = Class { effect: Effect::Meter, clsid: guid("4FC3B166-972A-40CF-BC37-7DB03DB2FBA3"), name: "VolumeMeter", flags: IN_PLACE, rules: SAME, kind: &KIND };
static METER_7: Class = Class { effect: Effect::Meter, clsid: CLSID_VOLUME_METER_7, name: "VolumeMeter", flags: IN_PLACE, rules: SAME_7, kind: &KIND_7 };

static REVERBS: [Class; 3] = [
    Class { effect: Effect::Reverb(ReverbLayout::Win10), clsid: CLSID_REVERB, name: "Reverb", flags: 0x1E, rules: REVERB, kind: &KIND },
    Class { effect: Effect::Reverb(ReverbLayout::V8), clsid: CLSID_REVERB, name: "Reverb", flags: 0x1E, rules: REVERB, kind: &KIND },
    Class { effect: Effect::Reverb(ReverbLayout::V7), clsid: CLSID_REVERB_7, name: "Reverb", flags: 0x1E, rules: Rules { channels: Channels::Spread { wide: false }, ..SAME_7 }, kind: &KIND_7 },
];
const CLSID_REVERB: Guid = guid("C2633B16-471B-4498-B8C5-4F0959E2EC09");
pub const CLSID_VOLUME_METER_7: Guid = guid("CAC1105F-619B-4D04-831A-44E1CBF12D57");
pub const CLSID_REVERB_7: Guid = guid("6A93130E-1D53-41D1-A9CF-E758800BB179");

/// CreateFX's.
static FX: [Class; 4] = [
    Class { effect: Effect::Equalizer, clsid: guid("F5E01117-D6C4-485A-A3F5-695196F3DBFA"), name: "EQ", flags: IN_PLACE, rules: Rules { rates: (22_000, 48_000), ..SAME }, kind: &KIND },
    Class { effect: Effect::Limiter, clsid: guid("C4137916-2BE1-46FD-8599-441536F49856"), name: "Mastering Limiter", flags: IN_PLACE, rules: SAME, kind: &KIND },
    Class { effect: Effect::Room, clsid: guid("7D9ACA56-CB68-4807-B632-B137352E8596"), name: "Reverb", flags: IN_PLACE, rules: Rules { channels: Channels::Few, ..SAME }, kind: &KIND },
    Class { effect: Effect::Echo, clsid: guid("5039D740-F736-449A-84D3-A56202557B87"), name: "Echo", flags: IN_PLACE, rules: SAME, kind: &KIND },
];

/// FXEQ_DEFAULT_*, FXMASTERINGLIMITER_DEFAULT_*, FXREVERB_DEFAULT_*.
const EQUALIZER_DEFAULTS: [f32; 12] = [100.0, 1.0, 1.0, 800.0, 1.0, 1.0, 2000.0, 1.0, 1.0, 10000.0, 1.0, 1.0];
const LIMITER_DEFAULTS: [u32; 2] = [6, 1000];
const ROOM_DEFAULTS: [f32; 2] = [0.9, 0.6];
/// FXECHO_DEFAULT_DELAY in milliseconds, which is also how long a delay
/// can be unless the program says otherwise. FXECHO_MAX_DELAY (2000) is not
/// enforced; ours ends where the memory for it would get out of hand.
const USUAL_DELAY: f32 = 500.0;
const LONGEST_DELAY: f32 = 10_000.0;

impl Effect {
    /// Bytes of its parameters.
    fn size(self) -> usize {
        match self {
            Effect::Meter => 0,
            Effect::Reverb(layout) => layout.size(),
            Effect::Equalizer => 48,
            Effect::Limiter | Effect::Room => 8,
            Effect::Echo => 12,
        }
    }

    /// Its parameters until others are set.
    fn defaults(self, longest: f32) -> Vec<u8> {
        let floats = |all: &[f32]| all.iter().flat_map(|v| v.to_le_bytes()).collect();
        match self {
            Effect::Meter => Vec::new(),
            Effect::Reverb(layout) => layout.defaults(),
            Effect::Equalizer => floats(&EQUALIZER_DEFAULTS),
            Effect::Limiter => LIMITER_DEFAULTS.iter().flat_map(|v| v.to_le_bytes()).collect(),
            Effect::Room => floats(&ROOM_DEFAULTS),
            Effect::Echo => floats(&[0.5, 0.5, longest.min(USUAL_DELAY)]),
        }
    }

    /// Whether it goes on sounding while its input is silent. The others
    /// leave a silent buffer alone.
    fn has_tail(self) -> bool {
        matches!(self, Effect::Reverb(_) | Effect::Echo)
    }

    fn make(self, channels: (usize, usize), rate: u32, longest: f32) -> Option<Box<dyn Dsp>> {
        Some(match self {
            Effect::Meter => return None,
            Effect::Reverb(layout) => Box::new(reverb::Reverb::new(Some(layout), channels, rate)),
            Effect::Equalizer => Box::new(eq::Equalizer::new(channels.0, rate)),
            Effect::Limiter => Box::new(limiter::Limiter::new(channels.0, rate)),
            Effect::Room => Box::new(reverb::Reverb::new(None, channels, rate)),
            Effect::Echo => Box::new(echo::Echo::new(channels.0, rate, longest)),
        })
    }
}

// --------------------------------------------------------- the object ----

/// Words that one thread writes and another reads without either waiting
/// for the other for longer than a copy takes: parameters on their way to
/// the mixing thread, and what programs read back.
struct Shared {
    /// Odd while they are being written.
    turn: AtomicU32,
    words: [AtomicU32; WORDS],
}

/// The meter's channels, then a peak and a mean for each.
const WORDS: usize = 1 + 2 * MAX_CHANNELS as usize;

impl Shared {
    fn new() -> Shared {
        Shared { turn: AtomicU32::new(0), words: [const { AtomicU32::new(0) }; WORDS] }
    }

    fn write(&self, words: impl Iterator<Item = u32>) {
        let turn = self.turn.load(Ordering::Relaxed);
        self.turn.store(turn.wrapping_add(1) | 1, Ordering::Relaxed);
        fence(Ordering::Release);
        for (to, word) in self.words.iter().zip(words) {
            to.store(word, Ordering::Relaxed);
        }
        self.turn.store((turn | 1).wrapping_add(1), Ordering::Release);
    }

    /// A consistent copy, and its turn.
    fn read(&self) -> ([u32; WORDS], u32) {
        loop {
            let turn = self.turn.load(Ordering::Acquire);
            let words = core::array::from_fn(|i| self.words[i].load(Ordering::Relaxed));
            fence(Ordering::Acquire);
            if turn & 1 == 0 && self.turn.load(Ordering::Relaxed) == turn {
                return (words, turn);
            }
            core::hint::spin_loop();
        }
    }

    fn write_bytes(&self, bytes: &[u8]) {
        self.write(bytes.chunks(4).map(|c| {
            let mut word = [0; 4];
            word[..c.len()].copy_from_slice(c);
            u32::from_le_bytes(word)
        }));
    }
}

/// The bytes of words from [`Shared::write_bytes`].
fn bytes(words: &[u32; WORDS]) -> [u8; 4 * WORDS] {
    let mut out = [0; 4 * WORDS];
    for (to, word) in out.chunks_exact_mut(4).zip(words) {
        to.copy_from_slice(&word.to_le_bytes());
    }
    out
}

/// An effect. Its interfaces' callers are what XAPO's rules allow: one
/// thread at a time for everything but GetParameters and SetParameters.
#[repr(C)]
struct Object {
    head: Head,
    xapo: Face<XapoTable>,
    parameters: Face<XapoParametersTable>,
    class: &'static Class,
    /// The parameters set last, and those of the last pass (the meter: its
    /// levels), which GetParameters answers with.
    wanted: Shared,
    current: Shared,
    inner: UnsafeCell<Inner>,
}

struct Inner {
    /// Channels in and out and the most frames, while it is locked.
    locked: Option<(usize, usize, u32)>,
    dsp: Option<Box<dyn Dsp>>,
    /// The turn of `wanted` that `dsp` has, if any.
    has: Option<u32>,
    /// Whether the last pass was switched on.
    on: bool,
    /// The echo's longest delay.
    longest: f32,
}

static KIND: Kind = Kind {
    faces: &[(IID_XAPO, offset_of!(Object, xapo)), (IID_XAPO_PARAMETERS, offset_of!(Object, parameters))],
    destroy,
};
static KIND_7: Kind = Kind {
    faces: &[(IID_XAPO_7, offset_of!(Object, xapo)), (IID_XAPO_PARAMETERS_7, offset_of!(Object, parameters))],
    destroy,
};
static XAPO: XapoTable = XapoTable {
    unknown: UNKNOWN,
    registration,
    input_supported,
    output_supported,
    initialize,
    reset,
    lock,
    unlock,
    process,
    input_frames: same_frames,
    output_frames: same_frames,
};
static PARAMETERS: XapoParametersTable = XapoParametersTable { unknown: UNKNOWN, set, get };

/// A new object with one reference: its IXAPO, which is its IUnknown too.
fn create(class: &'static Class, longest: f32) -> *mut c_void {
    let object = Box::into_raw(Box::new(Object {
        head: Head { refs: AtomicU32::new(1), kind: class.kind },
        xapo: Face { table: &XAPO, object: core::ptr::null() },
        parameters: Face { table: &PARAMETERS, object: core::ptr::null() },
        class,
        wanted: Shared::new(),
        current: Shared::new(),
        inner: UnsafeCell::new(Inner { locked: None, dsp: None, has: None, on: false, longest }),
    }));
    // SAFETY: fresh and whole; nobody else has it yet.
    unsafe {
        (*object).xapo.object = object.cast();
        (*object).parameters.object = object.cast();
        // Measured: the other effects have their parameters once locked.
        if matches!(class.effect, Effect::Equalizer | Effect::Limiter) {
            (*object).current.write_bytes(&class.effect.defaults(longest));
        }
        (&raw mut (*object).xapo).cast()
    }
}

unsafe fn destroy(object: *mut Head) {
    // SAFETY: made by `create`, and its last reference is gone.
    drop(unsafe { Box::from_raw(object.cast::<Object>()) });
}

/// The object behind either of its interface pointers.
unsafe fn object<'a>(this: *mut c_void) -> &'a Object {
    // SAFETY: the interface functions get pointers `query` or `create` gave
    // out; the caller holds a reference.
    unsafe { &*(*this.cast::<Face<c_void>>()).object.cast::<Object>() }
}

/// The part only one thread uses.
#[allow(clippy::mut_from_ref)]
unsafe fn inner(object: &Object) -> &mut Inner {
    // SAFETY: XAPO's rules (see `Object`); each function takes it once.
    unsafe { &mut *object.inner.get() }
}

unsafe extern "system" fn registration(this: *mut c_void, out: *mut *mut Registration) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    let made = opos_com::alloc(size_of::<Registration>()).cast::<Registration>();
    if made.is_null() {
        return E_OUTOFMEMORY;
    }
    let text = |s: &str| {
        let mut wide = [0; 256];
        wide.iter_mut().zip(s.encode_utf16()).for_each(|(to, c)| *to = c);
        wide
    };
    // SAFETY: the caller's pointers; a fresh block.
    unsafe {
        let class = object(this).class;
        made.write_unaligned(Registration {
            clsid: class.clsid,
            name: text(class.name),
            copyright: text("Copyright (c) Microsoft Corporation"),
            major: 1,
            minor: 0,
            flags: class.flags,
            min_inputs: 1,
            max_inputs: 1,
            min_outputs: 1,
            max_outputs: 1,
        });
        out.write_unaligned(made);
    }
    S_OK
}

/// Whether the effect takes an input beside a given output. The reverb
/// leaves the question open, as on Windows.
unsafe extern "system" fn input_supported(this: *mut c_void, output: *const WaveFormat, input: *const WaveFormat, out: *mut *mut WaveFormat) -> i32 {
    // SAFETY: the caller's pointers.
    unsafe {
        let class = object(this).class;
        if matches!(class.effect, Effect::Reverb(_)) { E_NOTIMPL } else { class.rules.supported(output, input, out) }
    }
}

unsafe extern "system" fn output_supported(this: *mut c_void, input: *const WaveFormat, output: *const WaveFormat, out: *mut *mut WaveFormat) -> i32 {
    // SAFETY: the caller's pointers.
    unsafe { object(this).class.rules.supported(input, output, out) }
}

/// Only the echo reads the data: its longest delay in milliseconds, for
/// which it does not look at the size.
unsafe extern "system" fn initialize(this: *mut c_void, data: *const c_void, _size: u32) -> i32 {
    // SAFETY: the caller's pointers; FXECHO_INITDATA is one float.
    unsafe {
        let object = object(this);
        if object.class.effect == Effect::Echo && !data.is_null() {
            inner(object).longest = within(data.cast::<f32>().read_unaligned(), 0.0, LONGEST_DELAY);
        }
    }
    S_OK
}

unsafe extern "system" fn reset(this: *mut c_void) {
    // SAFETY: the caller's pointer.
    unsafe {
        let object = object(this);
        let inner = inner(object);
        if let Some(dsp) = &mut inner.dsp {
            dsp.reset();
        }
        if let (Effect::Meter, Some((channels, _, _))) = (object.class.effect, inner.locked) {
            silence(&object.current, channels);
        }
    }
}

/// The levels of a pass without sound.
fn silence(levels: &Shared, channels: usize) {
    levels.write(core::iter::once(channels as u32).chain(core::iter::repeat_n(0, 2 * channels)));
}

/// Windows's effects look at little here: not at the number of buffers,
/// not whether the formats are ones they said they support.
unsafe extern "system" fn lock(this: *mut c_void, _inputs: u32, input: *const LockParameters, _outputs: u32, output: *const LockParameters) -> i32 {
    if input.is_null() || output.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's pointers, checked for null.
    unsafe {
        let object = object(this);
        let (input, output) = (input.read_unaligned(), output.read_unaligned());
        if input.format.is_null() || output.format.is_null() {
            return E_INVALIDARG;
        }
        let (from, to) = (input.format.read_unaligned(), output.format.read_unaligned());
        if from.channels == 0 || to.channels == 0 {
            return E_INVALIDARG;
        }
        let effect = object.class.effect;
        let refused = match effect {
            Effect::Meter => from.channels != to.channels || !formats::is_float(input.format) || !formats::is_float(output.format),
            Effect::Reverb(_) => !(REVERB_RATES.0..=REVERB_RATES.1).contains(&{ from.rate }) || input.frames != output.frames || input.frames == 0,
            _ => false,
        };
        if refused || u32::from(from.channels.max(to.channels)) > MAX_CHANNELS {
            return E_FORMAT_UNSUPPORTED;
        }
        let inner = inner(object);
        let channels = (usize::from(from.channels), usize::from(to.channels));
        inner.dsp = effect.make(channels, from.rate.clamp(MIN_RATE, MAX_RATE), inner.longest);
        inner.locked = Some((channels.0, channels.1, input.frames));
        inner.on = false;
        inner.has = None;
        if effect == Effect::Meter {
            silence(&object.current, channels.0);
        } else if object.wanted.read().1 == 0 || matches!(effect, Effect::Room | Effect::Echo) {
            // These two forget their parameters each time; the others keep
            // them from one lock to the next.
            let defaults = effect.defaults(inner.longest);
            object.wanted.write_bytes(&defaults);
            object.current.write_bytes(&defaults);
        }
    }
    S_OK
}

unsafe extern "system" fn unlock(this: *mut c_void) {
    // SAFETY: the caller's pointer.
    unsafe {
        let object = object(this);
        let inner = inner(object);
        (inner.locked, inner.dsp) = (None, None);
        if object.class.effect == Effect::Meter {
            silence(&object.current, 0);
        }
    }
}

unsafe extern "system" fn same_frames(_this: *mut c_void, frames: u32) -> u32 {
    frames
}

unsafe extern "system" fn process(this: *mut c_void, _inputs: u32, input: *const ProcessParameters, _outputs: u32, output: *mut ProcessParameters, on: i32) {
    // SAFETY: the caller's pointers; the buffers have the frames they say,
    // in the channels the effect was locked for, and may be the same one,
    // which slices of cells allow.
    unsafe {
        let object = object(this);
        let inner = inner(object);
        let Some((from, to, most)) = inner.locked else { return };
        if input.is_null() || output.is_null() {
            return;
        }
        let (input, mut given) = (input.read_unaligned(), output.read_unaligned());
        let (source, target) = (input.buffer.cast::<Cell<f32>>(), given.buffer.cast::<Cell<f32>>());
        if source.is_null() || target.is_null() || !source.is_aligned() || !target.is_aligned() {
            return;
        }
        let frames = input.frames as usize;
        let samples = core::slice::from_raw_parts(source, frames * from);
        let out = core::slice::from_raw_parts(target, frames * to);
        let (sound, on) = (input.flags != BUFFER_SILENT, on != 0);
        let effect = object.class.effect;
        given.frames = input.frames;
        given.flags = if sound { BUFFER_VALID } else { BUFFER_SILENT };
        if let Some(dsp) = &mut inner.dsp {
            let (words, turn) = object.wanted.read();
            if inner.has != Some(turn) {
                inner.has = Some(turn);
                dsp.set(&bytes(&words)[..effect.size()]);
                object.current.write(words[..effect.size().div_ceil(4)].iter().copied());
            }
            let before = core::mem::replace(&mut inner.on, on);
            if (on || before) && (sound || effect.has_tail()) {
                dsp.run(samples, out, sound, Blend::new(before, on, frames));
                given.flags = BUFFER_VALID;
            } else if sound && matches!(effect, Effect::Reverb(_)) {
                pass_by(samples, out, from, to);
            }
            if before && !on && effect == Effect::Echo {
                dsp.reset();
            }
        } else if on && sound {
            let level = |c: usize| meter::level(samples.iter().skip(c).step_by(from).map(Cell::get), most);
            let levels: [meter::Level; MAX_CHANNELS as usize] = core::array::from_fn(|c| if c < from { level(c) } else { meter::Level::default() });
            let levels = &levels[..from];
            object.current.write(core::iter::once(from as u32).chain(levels.iter().map(|l| l.peak.to_bits())).chain(levels.iter().map(|l| l.rms.to_bits())));
        } else {
            silence(&object.current, from);
        }
        output.write_unaligned(given);
    }
}

/// What a reverb that is off does: the input goes to the front speakers.
fn pass_by(input: &[Cell<f32>], out: &[Cell<f32>], from: usize, to: usize) {
    for (i, o) in input.chunks_exact(from).zip(out.chunks_exact(to)) {
        let (left, right) = (i[0].get(), i[usize::from(from > 1)].get());
        for (c, o) in o.iter().enumerate() {
            o.set(match c {
                0 if to == 1 && from > 1 => 0.5 * (left + right),
                0 => left,
                1 => right,
                _ => 0.0,
            });
        }
    }
}

/// Parameters take effect, and are answered by GetParameters, from the next
/// pass on, whatever their values. Too short a block is not taken (Windows
/// reads past its end).
unsafe extern "system" fn set(this: *mut c_void, parameters: *const c_void, size: u32) {
    // SAFETY: the caller's pointers.
    unsafe {
        let object = object(this);
        let wanted = object.class.effect.size();
        if wanted != 0 && !parameters.is_null() && size as usize >= wanted {
            object.wanted.write_bytes(core::slice::from_raw_parts(parameters.cast::<u8>(), wanted));
        }
    }
}

/// XAUDIO2FX_VOLUMEMETER_LEVELS.
#[repr(C, packed)]
#[derive(Clone, Copy)]
struct Levels {
    peaks: *mut f32,
    means: *mut f32,
    channels: u32,
}

unsafe extern "system" fn get(this: *mut c_void, parameters: *mut c_void, size: u32) {
    if parameters.is_null() {
        return;
    }
    // SAFETY: the caller's pointers; the meter's lists have as many
    // elements as they say.
    unsafe {
        let object = object(this);
        let words = object.current.read().0;
        let known = object.class.effect.size();
        if known != 0 {
            let have = bytes(&words);
            core::ptr::copy_nonoverlapping(have.as_ptr(), parameters.cast::<u8>(), known.min(size as usize));
            return;
        }
        let have = words[0] as usize;
        if have == 0 {
            return; // not locked
        }
        // More channels than there are have no sound.
        let asked = parameters.cast::<Levels>().read_unaligned();
        for (list, first) in [(asked.peaks, 1), (asked.means, 1 + have)] {
            for c in 0..asked.channels as usize {
                if !list.is_null() {
                    list.add(c).write_unaligned(if c < have { f32::from_bits(words[first + c]) } else { 0.0 });
                }
            }
        }
    }
}

// ------------------------------------------------------- the DLL's way ----

/// CreateAudioVolumeMeter's object.
pub fn create_volume_meter() -> *mut c_void {
    create(&METER, 0.0)
}

/// The class AudioVolumeMeter of 2.7.
pub fn create_volume_meter_7() -> *mut c_void {
    create(&METER_7, 0.0)
}

/// CreateAudioReverb's object (V8: that of xaudio2_8.dll and of
/// CreateAudioReverbV2_8), or 2.7's class AudioReverb.
pub fn create_reverb(kind: ReverbLayout) -> *mut c_void {
    create(&REVERBS[kind as usize], 0.0)
}

/// CreateFX. A class it does not know is E_OUTOFMEMORY and leaves `out`
/// alone; `init` matters to the echo only, and its size to nobody.
///
/// # Safety
/// `clsid` points to a GUID, `init` is null or points to the class's
/// initialization data, `out` is null or takes a pointer.
pub unsafe fn create_fx(clsid: *const Guid, init: *const c_void, _len: u32, out: *mut *mut c_void) -> i32 {
    if clsid.is_null() || out.is_null() {
        return E_POINTER;
    }
    // SAFETY: the caller's contract.
    unsafe {
        let wanted = clsid.read_unaligned();
        let Some(class) = FX.iter().find(|class| class.clsid == wanted) else {
            return E_OUTOFMEMORY;
        };
        let longest = if class.effect == Effect::Echo && !init.is_null() { within(init.cast::<f32>().read_unaligned(), 0.0, LONGEST_DELAY) } else { USUAL_DELAY };
        out.write_unaligned(create(class, longest));
    }
    S_OK
}
