//! IXAudio2 of 2.9 and of 2.7: their tables, and how voices are made.

use crate::abi::{self, Details, DeviceDetails, E_INVALID_CALL, E_INVALIDARG, E_OUTOFMEMORY, EffectChain, IID_EXTENSION, IID_XAUDIO2_7, IID_XAUDIO2_9, Performance, S_OK, Sends, WaveFormat};
use crate::device;
use crate::effect::Chain;
use crate::format;
use crate::instance::{Instance, QUANTUM_1024, UNKNOWN, Version, Voices};
use crate::voice::{Kind, Plan, Sent, Voice, read_sends, routes, send_rate};
use alloc::vec;
use alloc::vec::Vec;
use core::ffi::c_void;
use core::mem::offset_of;
use core::ptr::null_mut;
use opos_com::{Guid, IID_IUNKNOWN, Unknown};
use opos_xaudio::{Effects, Engine, Error, Format};

type Raw = *mut c_void;

/// What XAudio2Create accepts: with it the debug engine, stopping when idle
/// and two bits without a name.
const ENGINE_FLAGS: u32 = 0x0001 | 0x0400 | 0x0800 | 0x2000 | QUANTUM_1024;
/// Every kind of voice takes this bit, which has no name.
const VOICE_UNNAMED: u32 = 0x0400;
const SOURCE_FLAGS: u32 = abi::VOICE_NOPITCH | abi::VOICE_NOSRC | abi::VOICE_USEFILTER | VOICE_UNNAMED;
const SUBMIX_FLAGS: u32 = abi::VOICE_USEFILTER | VOICE_UNNAMED;
const MASTER_FLAGS: u32 = VOICE_UNNAMED | 0x1000 | 0x4000 | abi::NO_VIRTUAL_CLIENT | MASTER_VIRTUAL;
/// What a mastering voice's details show: it goes through Windows's virtual
/// audio client.
const MASTER_VIRTUAL: u32 = 0x2_0000;
/// AUDIO_STREAM_CATEGORY's last value.
const LAST_CATEGORY: u32 = 11;

type CreateSource = unsafe extern "system" fn(Raw, *mut Raw, *const WaveFormat, u32, f32, Raw, *const Sends, *const EffectChain) -> i32;
type CreateSubmix = unsafe extern "system" fn(Raw, *mut Raw, u32, u32, u32, u32, *const Sends, *const EffectChain) -> i32;

/// What both versions' tables have, one after the other.
#[repr(C)]
struct CommonTable {
    register: unsafe extern "system" fn(Raw, Raw) -> i32,
    unregister: unsafe extern "system" fn(Raw, Raw),
    create_source: CreateSource,
    create_submix: CreateSubmix,
}

#[repr(C)]
struct LastTable {
    start: unsafe extern "system" fn(Raw) -> i32,
    stop: unsafe extern "system" fn(Raw),
    commit: unsafe extern "system" fn(Raw, u32) -> i32,
    performance: unsafe extern "system" fn(Raw, *mut Performance),
    debug: unsafe extern "system" fn(Raw, *const c_void, *mut c_void),
}

/// IXAudio2 of 2.8 and 2.9.
#[repr(C)]
struct EngineTable {
    unknown: Unknown,
    common: CommonTable,
    create_master: unsafe extern "system" fn(Raw, *mut Raw, u32, u32, u32, *const u16, *const EffectChain, u32) -> i32,
    last: LastTable,
}

/// IXAudio2 of 2.7.
#[repr(C)]
struct EngineTable7 {
    unknown: Unknown,
    device_count: unsafe extern "system" fn(Raw, *mut u32) -> i32,
    device_details: unsafe extern "system" fn(Raw, u32, *mut DeviceDetails) -> i32,
    initialize: unsafe extern "system" fn(Raw, u32, u32) -> i32,
    common: CommonTable,
    create_master: unsafe extern "system" fn(Raw, *mut Raw, u32, u32, u32, u32, *const EffectChain) -> i32,
    last: LastTable,
}

/// IXAudio2Extension.
#[repr(C)]
struct ExtensionTable {
    unknown: Unknown,
    quantum: unsafe extern "system" fn(Raw, *mut u32, *mut u32),
    processor: unsafe extern "system" fn(Raw, *mut u32),
}

const COMMON: CommonTable = CommonTable { register, unregister, create_source, create_submix };
const LAST: LastTable = LastTable { start, stop, commit, performance, debug };
static ENGINE: EngineTable = EngineTable { unknown: UNKNOWN, common: COMMON, create_master, last: LAST };
static ENGINE_7: EngineTable7 = EngineTable7 { unknown: UNKNOWN, device_count, device_details, initialize, common: COMMON, create_master: create_master_7, last: LAST };
static EXTENSION: ExtensionTable = ExtensionTable { unknown: UNKNOWN, quantum, processor };

static KIND: opos_com::Kind = opos_com::Kind {
    faces: &[(IID_IUNKNOWN, offset_of!(Instance, identity)), (IID_XAUDIO2_9, offset_of!(Instance, main)), (IID_EXTENSION, offset_of!(Instance, extension))],
    destroy: Instance::destroy,
};
static KIND_7: opos_com::Kind = opos_com::Kind {
    faces: &[(IID_IUNKNOWN, offset_of!(Instance, identity)), (IID_XAUDIO2_7, offset_of!(Instance, main))],
    destroy: Instance::destroy,
};

fn opaque<T>(table: &'static T) -> &'static () {
    // SAFETY: a static's address; a `()` has no bytes to be wrong.
    unsafe { &*(&raw const *table).cast() }
}

/// XAudio2Create and its two siblings.
///
/// # Safety
/// `out` is null or takes a pointer.
pub unsafe fn create(out: *mut Raw, flags: u32, processor: u32) -> i32 {
    if out.is_null() || flags & !ENGINE_FLAGS != 0 {
        return E_INVALID_CALL;
    }
    // Processor 0 stands for "any" and is given back as the first.
    let Some(object) = Instance::new(Version::V9, &KIND, opaque(&ENGINE), opaque(&EXTENSION), flags, processor.max(1)) else {
        return E_OUTOFMEMORY;
    };
    // SAFETY: the caller's contract; the object lives until its last release.
    unsafe { out.write_unaligned((&raw mut (*object).main).cast()) };
    S_OK
}

/// 2.7's class: a new engine, asked for interface `iid`.
pub fn create_7(iid: &Guid, out: *mut Raw) -> i32 {
    let Some(object) = Instance::new(Version::V7, &KIND_7, opaque(&ENGINE_7), opaque(&EXTENSION), 0, 1) else {
        return E_OUTOFMEMORY;
    };
    // SAFETY: a new object, whose first reference goes when `query` took its own.
    unsafe {
        let face = (&raw mut (*object).main).cast();
        let status = opos_com::query(face, iid, out);
        opos_com::release(face);
        status
    }
}

/// CreateAudioVolumeMeter and CreateAudioReverb: a new effect.
///
/// # Safety
/// `out` is null or takes a pointer.
pub unsafe fn give_effect(out: *mut Raw, make: impl FnOnce() -> Raw) -> i32 {
    if out.is_null() {
        return opos_com::E_POINTER;
    }
    // SAFETY: the caller's contract.
    unsafe { out.write_unaligned(make()) };
    S_OK
}

/// 2.7's classes of effects: interface `iid` of `effect`, whose reference
/// this takes.
pub fn effect_class(effect: Raw, iid: &Guid, out: *mut Raw) -> i32 {
    // SAFETY: an object of `fx`, new and nobody else's.
    unsafe {
        let status = opos_com::query(effect, iid, out);
        opos_com::release(effect);
        status
    }
}

/// The engine behind a program's pointer.
///
/// # Safety
/// `this` is a living engine: XAudio2's contract for every function below,
/// as is that the other pointers are what its header says.
unsafe fn instance<'a>(this: Raw) -> &'a Instance {
    // SAFETY: the caller's contract.
    unsafe { Instance::of(this) }
}

unsafe fn give<T>(out: *mut T, value: T) {
    if !out.is_null() {
        // SAFETY: the program's place for a `T`.
        unsafe { out.write_unaligned(value) };
    }
}

fn code<T>(result: Result<T, i32>) -> i32 {
    result.err().unwrap_or(S_OK)
}

// ------------------------------------------------------------ engine ----

unsafe extern "system" fn register(this: Raw, callback: Raw) -> i32 {
    // SAFETY: see `instance`.
    let i = unsafe { instance(this) };
    if i.version == Version::V9 && (callback.is_null() || i.inside()) {
        return E_INVALID_CALL;
    }
    if !callback.is_null() {
        i.register(callback);
    }
    S_OK
}

unsafe extern "system" fn unregister(this: Raw, callback: Raw) {
    // SAFETY: see `instance`.
    let i = unsafe { instance(this) };
    if !i.inside() {
        i.unregister(callback);
    }
}

unsafe extern "system" fn start(this: Raw) -> i32 {
    // SAFETY: see `instance`.
    let i = unsafe { instance(this) };
    if i.inside() {
        // It runs: this is one of its passes.
        return if i.version == Version::V7 { S_OK } else { E_INVALID_CALL };
    }
    if !i.runs() {
        i.run(true);
    }
    S_OK
}

unsafe extern "system" fn stop(this: Raw) {
    // SAFETY: see `instance`.
    let i = unsafe { instance(this) };
    if !i.inside() {
        i.run(false);
    }
}

unsafe extern "system" fn commit(this: Raw, operation: u32) -> i32 {
    // SAFETY: see `instance`.
    let i = unsafe { instance(this) };
    if operation == abi::INVALID_OPSET && i.version == Version::V9 {
        return E_INVALID_CALL;
    }
    i.with(|engine, _| engine.commit(operation)).map_or(E_INVALID_CALL, |()| S_OK)
}

unsafe extern "system" fn performance(this: Raw, out: *mut Performance) {
    // SAFETY: see `instance`.
    unsafe { give(out, instance(this).performance()) };
}

/// There is no trace to be configured.
unsafe extern "system" fn debug(_this: Raw, _configuration: *const c_void, _reserved: *mut c_void) {}

unsafe extern "system" fn quantum(this: Raw, numerator: *mut u32, denominator: *mut u32) {
    // SAFETY: see `instance`.
    unsafe {
        let (n, d) = instance(this).quantum();
        give(numerator, n);
        give(denominator, d);
    }
}

unsafe extern "system" fn processor(this: Raw, out: *mut u32) {
    // SAFETY: see `instance`.
    unsafe { give(out, instance(this).processor) };
}

unsafe extern "system" fn device_count(_this: Raw, out: *mut u32) -> i32 {
    // SAFETY: see `instance`.
    unsafe { give(out, device::count()) };
    S_OK
}

unsafe extern "system" fn device_details(_this: Raw, index: u32, out: *mut DeviceDetails) -> i32 {
    // SAFETY: see `instance`.
    code(device::details(index).map(|d| unsafe { give(out, d) }))
}

/// Everything is ready before; any flags and processors will do.
unsafe extern "system" fn initialize(_this: Raw, _flags: u32, _processor: u32) -> i32 {
    S_OK
}

// ------------------------------------------------------- new voices ----

/// Makes a voice in the engine and its object; `make` is the engine's part.
fn add(i: &Instance, plan: Plan, mut chain: Chain, make: impl FnOnce(&mut Engine, &Plan, Effects) -> Result<opos_xaudio::Voice, Error>) -> Result<*mut Voice, i32> {
    let effects = core::mem::take(&mut chain.effects);
    let made = i.with(|engine, voices| {
        // Another thread may have ended one since they were read.
        if !voices.hold(&plan.sends) {
            return Err(Error::NoVoice);
        }
        let id = make(engine, &plan, effects)?;
        Ok::<_, Error>(Voice::add(i, engine, voices, id, plan, chain))
    });
    made.and_then(Result::ok).ok_or(E_INVALID_CALL)
}

/// What a voice's sends are, and the rate they want.
unsafe fn sends(i: &Instance, list: *const Sends) -> Result<Vec<Sent>, i32> {
    // SAFETY: the caller's list.
    i.with(|_, voices: &mut Voices| if voices.master.is_null() { Err(E_INVALID_CALL) } else { unsafe { read_sends(i.version, voices, list) } }).unwrap_or(Err(E_INVALID_CALL))
}

/// A rate as submix and mastering voices have it, a whole number of frames
/// a pass: up below 32,000, down from there.
fn rounded(i: &Instance, rate: u32) -> Result<u32, i32> {
    if i.version == Version::V9 && !(abi::MIN_RATE..=abi::MAX_RATE).contains(&rate) {
        return Err(E_INVALID_CALL);
    }
    let rate = rate.clamp(abi::MIN_RATE, abi::MAX_RATE);
    let step = i.quantum().1;
    Ok(match rate {
        192_000 => rate,
        44_100 if step == 375 => 43_875,
        0..32_000 => rate.next_multiple_of(step),
        32_000 if step == 375 => 32_250,
        _ => rate / step * step,
    })
}

fn channel_count(i: &Instance, channels: u32) -> Result<u32, i32> {
    match channels {
        1..=abi::MAX_CHANNELS => Ok(channels),
        0 => Err(E_INVALID_CALL),
        _ if i.version == Version::V7 => Err(abi::E_XAPO_CREATION_FAILED),
        _ => Err(E_INVALID_CALL),
    }
}

unsafe extern "system" fn create_source(this: Raw, out: *mut Raw, format: *const WaveFormat, flags: u32, max_ratio: f32, callback: Raw, list: *const Sends, chain: *const EffectChain) -> i32 {
    // SAFETY: see `instance`.
    let i = unsafe { instance(this) };
    let strict = i.version == Version::V9;
    let make = || {
        if strict && i.inside() || out.is_null() || strict && flags & !SOURCE_FLAGS != 0 {
            return Err(E_INVALID_CALL);
        }
        if strict && !(abi::MIN_RATIO..=abi::MAX_RATIO).contains(&max_ratio) {
            return Err(E_INVALID_CALL);
        }
        // 2.7 takes any ratio and rate, the engine only what has a meaning.
        let max_ratio = if max_ratio.is_nan() { abi::MAX_RATIO } else { max_ratio.clamp(abi::MIN_RATIO, abi::MAX_RATIO) };
        // SAFETY: see `instance`.
        let (format, sends) = unsafe { (format::read(i.version, format)?, sends(i, list)?) };
        let rate = format.rate.clamp(abi::MIN_RATE, abi::MAX_RATE);
        let to = send_rate(&sends).unwrap_or(rate);
        // Without a converter the rates must be the same (2.7 lets it pass
        // and plays at the wrong speed; here it is converted).
        let same = rate == to;
        if strict && flags & abi::VOICE_NOSRC != 0 && !same {
            return Err(E_INVALID_CALL);
        }
        // SAFETY: see `instance`.
        let chain = unsafe { Chain::take(i.version, chain, format.channels, to, i.frames(to))? };
        let shown = if flags & abi::VOICE_NOSRC != 0 { flags | abi::VOICE_NOPITCH } else { flags };
        let mut wanted = shown & (abi::VOICE_NOPITCH | abi::VOICE_USEFILTER);
        if same {
            wanted |= shown & abi::VOICE_NOSRC;
        }
        let plan = Plan { kind: Kind::Source, callback, details: Details { creation_flags: shown, active_flags: shown, channels: format.channels, rate: format.rate }, rate, format: Some(format), sends };
        let engine_format = Format { channels: format.channels, rate, sample: format.sample, mask: format.mask };
        add(i, plan, chain, |engine, plan, effects| engine.source(&engine_format, wanted, max_ratio, Some(&routes(&plan.sends)), effects))
    };
    // SAFETY: `out` was checked; it is touched only on success.
    code(make().map(|voice| unsafe { give(out, voice.cast()) }))
}

unsafe extern "system" fn create_submix(this: Raw, out: *mut Raw, channels: u32, rate: u32, flags: u32, stage: u32, list: *const Sends, chain: *const EffectChain) -> i32 {
    // SAFETY: see `instance`.
    let i = unsafe { instance(this) };
    let make = || {
        let strict = i.version == Version::V9;
        if out.is_null() || strict && (i.inside() || flags & !SUBMIX_FLAGS != 0) {
            return Err(E_INVALID_CALL);
        }
        let (channels, given, rate) = (channel_count(i, channels)?, rate, rounded(i, rate)?);
        // 2.7 lets 0 pass and shows it.
        let shown = if given == 0 { 0 } else { rate };
        // SAFETY: see `instance`.
        let (sends, chain) = unsafe { (sends(i, list)?, Chain::take(i.version, chain, channels, rate, i.frames(rate))?) };
        let plan = Plan { kind: Kind::Submix, callback: null_mut(), details: Details { creation_flags: flags, active_flags: flags, channels, rate: shown }, rate, format: None, sends };
        add(i, plan, chain, |engine, plan, effects| engine.submix(channels, rate, stage, flags & abi::VOICE_USEFILTER, Some(&routes(&plan.sends)), effects))
    };
    // SAFETY: as in `create_source`.
    code(make().map(|voice| unsafe { give(out, voice.cast()) }))
}

unsafe extern "system" fn create_master(this: Raw, out: *mut Raw, channels: u32, rate: u32, flags: u32, id: *const u16, chain: *const EffectChain, category: u32) -> i32 {
    // SAFETY: see `instance`.
    unsafe {
        if instance(this).inside() || out.is_null() || flags & !MASTER_FLAGS != 0 {
            return E_INVALID_CALL;
        }
        if category > LAST_CATEGORY {
            return E_INVALIDARG;
        }
        if let Err(code) = device::known(id) {
            return code;
        }
        let shown = if flags & abi::NO_VIRTUAL_CLIENT != 0 { 0 } else { flags | MASTER_VIRTUAL };
        code(master(this, channels, rate, shown, chain).map(|voice| give(out, voice.cast())))
    }
}

unsafe extern "system" fn create_master_7(this: Raw, out: *mut Raw, channels: u32, rate: u32, flags: u32, index: u32, chain: *const EffectChain) -> i32 {
    // SAFETY: see `instance`.
    unsafe {
        if out.is_null() || index >= device::count() {
            return E_INVALID_CALL;
        }
        code(master(this, channels, rate, flags, chain).map(|voice| give(out, voice.cast())))
    }
}

/// A mastering voice whose details show `flags`.
unsafe fn master(this: Raw, channels: u32, rate: u32, flags: u32, chain: *const EffectChain) -> Result<*mut Voice, i32> {
    // SAFETY: see `instance`.
    let i = unsafe { instance(this) };
    let channels = channel_count(i, if channels == 0 { device::CHANNELS } else { channels })?;
    let rate = rounded(i, if rate == 0 { device::DEVICE_RATE } else { rate })?;
    let first = i.with(|_, voices| voices.first_master()).ok_or(E_INVALID_CALL)?;
    // 2.7 has as many as a program likes. The engine has one, and those after
    // it are submixes in front of it.
    if !first.is_null() && i.version == Version::V9 {
        return Err(E_INVALID_CALL);
    }
    // SAFETY: see `instance`.
    let chain = unsafe { Chain::take(i.version, chain, channels, rate, i.frames(rate))? };
    let later = !first.is_null();
    let sends = if later { vec![Sent::plain(first)] } else { Vec::new() };
    let heard = chain.channels;
    let kind = if later { Kind::LaterMaster } else { Kind::Master };
    let plan = Plan { kind, callback: null_mut(), details: Details { creation_flags: flags, active_flags: flags, channels, rate }, rate, format: None, sends };
    let voice = add(i, plan, chain, |engine, plan, effects| if later { engine.submix(channels, rate, u32::MAX, 0, Some(&routes(&plan.sends)), effects) } else { engine.master(channels, rate, effects) })?;
    if !later {
        i.open_output(heard, rate);
    }
    Ok(voice)
}
