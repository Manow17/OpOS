//! The functions in the voices' tables. The tables are the same in 2.9 and
//! 2.7, but for what 2.9 has more at a table's end and in the arguments.

use super::{Kind, LOW_PASS, Sent, Voice, default_gains, mask as speakers_of, read_sends, routes, send_rate};
use crate::abi::{self, Details7, E_INVALID_CALL, E_INVALIDARG, EffectChain, FilterParameters, S_OK, Sends, SourceBuffer, VoiceState, XapoParametersTable, table as program};
use crate::effect::{Chain, release};
use crate::instance::{Version, Voices};
use crate::matrix::speakers;
use alloc::boxed::Box;
use alloc::vec;
use alloc::vec::Vec;
use core::ffi::c_void;
use core::slice;
use opos_xaudio::{Error, Filter, Set};

type Raw = *mut c_void;

/// 2.7's last kind of filter, the notch; the one-pole ones came later.
const HIGHEST_KIND_7: u32 = 3;

/// IXAudio2Voice.
#[repr(C)]
struct CommonTable {
    details: unsafe extern "system" fn(Raw, *mut c_void),
    set_outputs: unsafe extern "system" fn(Raw, *const Sends) -> i32,
    set_chain: unsafe extern "system" fn(Raw, *const EffectChain) -> i32,
    enable: unsafe extern "system" fn(Raw, u32, u32) -> i32,
    disable: unsafe extern "system" fn(Raw, u32, u32) -> i32,
    effect_state: unsafe extern "system" fn(Raw, u32, *mut i32),
    set_parameters: unsafe extern "system" fn(Raw, u32, *const u8, u32, u32) -> i32,
    parameters: unsafe extern "system" fn(Raw, u32, *mut c_void, u32) -> i32,
    set_filter: unsafe extern "system" fn(Raw, *const FilterParameters, u32) -> i32,
    filter: unsafe extern "system" fn(Raw, *mut FilterParameters),
    set_output_filter: unsafe extern "system" fn(Raw, Raw, *const FilterParameters, u32) -> i32,
    output_filter: unsafe extern "system" fn(Raw, Raw, *mut FilterParameters),
    set_volume: unsafe extern "system" fn(Raw, f32, u32) -> i32,
    volume: unsafe extern "system" fn(Raw, *mut f32),
    set_channels: unsafe extern "system" fn(Raw, u32, *const f32, u32) -> i32,
    channels: unsafe extern "system" fn(Raw, u32, *mut f32),
    set_matrix: unsafe extern "system" fn(Raw, Raw, u32, u32, *const f32, u32) -> i32,
    matrix: unsafe extern "system" fn(Raw, Raw, u32, u32, *mut f32),
    destroy: unsafe extern "system" fn(Raw),
}

/// IXAudio2SourceVoice.
#[repr(C)]
struct SourceTable {
    common: CommonTable,
    start: unsafe extern "system" fn(Raw, u32, u32) -> i32,
    stop: unsafe extern "system" fn(Raw, u32, u32) -> i32,
    submit: unsafe extern "system" fn(Raw, *const SourceBuffer, *const c_void) -> i32,
    flush: unsafe extern "system" fn(Raw) -> i32,
    discontinuity: unsafe extern "system" fn(Raw) -> i32,
    exit_loop: unsafe extern "system" fn(Raw, u32) -> i32,
    /// 2.7's has no flags.
    state: unsafe extern "system" fn(Raw, *mut VoiceState, u32),
    set_ratio: unsafe extern "system" fn(Raw, f32, u32) -> i32,
    ratio: unsafe extern "system" fn(Raw, *mut f32),
    set_rate: unsafe extern "system" fn(Raw, u32) -> i32,
}

/// IXAudio2MasteringVoice; 2.7's is only the common part.
#[repr(C)]
struct MasterTable {
    common: CommonTable,
    mask: unsafe extern "system" fn(Raw, *mut u32) -> i32,
}

const COMMON: CommonTable = CommonTable {
    details,
    set_outputs,
    set_chain,
    enable,
    disable,
    effect_state,
    set_parameters,
    parameters,
    set_filter,
    filter,
    set_output_filter,
    output_filter,
    set_volume,
    volume,
    set_channels,
    channels,
    set_matrix,
    matrix,
    destroy,
};
static SOURCE: SourceTable = SourceTable { common: COMMON, start, stop, submit, flush, discontinuity, exit_loop, state, set_ratio, ratio, set_rate };
static SUBMIX: CommonTable = COMMON;
static MASTER: MasterTable = MasterTable { common: COMMON, mask };

/// The table of a kind of voice, as the address a program reads it at.
pub fn table(kind: Kind) -> &'static () {
    let table = match kind {
        Kind::Source => (&raw const SOURCE).cast(),
        Kind::Submix => (&raw const SUBMIX).cast(),
        Kind::Master | Kind::LaterMaster => (&raw const MASTER).cast(),
    };
    // SAFETY: a static's address; a `()` has no bytes to be wrong.
    unsafe { &*table }
}

/// The voice behind a program's pointer.
///
/// # Safety
/// `this` is a living voice. So it is in every function below: XAudio2's
/// contract, as is that the other pointers are what its header says.
unsafe fn voice<'a>(this: Raw) -> &'a Voice {
    // SAFETY: the caller's contract.
    unsafe { &*this.cast::<Voice>() }
}

/// Writes an answer where the program wants it, if it wants it.
unsafe fn give<T>(out: *mut T, value: T) {
    if !out.is_null() {
        // SAFETY: the program's place for a `T`.
        unsafe { out.write_unaligned(value) };
    }
}

/// A program's array of floats, null being an empty one.
unsafe fn floats<'a>(array: *const f32, count: usize) -> &'a [f32] {
    if array.is_null() {
        return &[];
    }
    // SAFETY: the program's array of this many.
    unsafe { slice::from_raw_parts(array, count) }
}

// ------------------------------------------------------------ common ----

unsafe extern "system" fn details(this: Raw, out: *mut c_void) {
    // SAFETY: see `voice`.
    unsafe {
        let v = voice(this);
        let mut d = v.details;
        if v.kind == Kind::Source {
            d.rate = v.instance().locked(|| v.inner().source_rate);
        }
        if v.v7() {
            give(out.cast(), Details7 { creation_flags: d.creation_flags, channels: d.channels, rate: d.rate });
        } else {
            give(out.cast(), d);
        }
    }
}

unsafe extern "system" fn set_outputs(this: Raw, list: *const Sends) -> i32 {
    // SAFETY: see `voice`.
    let v = unsafe { voice(this) };
    let instance = v.instance();
    if matches!(v.kind, Kind::Master | Kind::LaterMaster) {
        return v.answer(None);
    }
    if instance.inside() && !v.v7() {
        return E_INVALID_CALL;
    }
    // SAFETY: see `voice`.
    let read = instance.with(|_, voices| unsafe { read_sends(instance.version, voices, list) });
    let mut sends = match read {
        Some(Ok(sends)) => sends,
        _ => return E_INVALID_CALL,
    };
    if !v.v7() && v.details.active_flags & abi::VOICE_NOSRC != 0 && send_rate(&sends).is_some_and(|r| r != v.details.rate) {
        return E_INVALID_CALL;
    }
    let work = move |engine: &mut opos_xaudio::Engine, voices: &Voices| {
        // Another thread may have ended one since they were read.
        if !voices.hold(&sends) {
            return Err(Error::NoVoice);
        }
        engine.set(v.id, Set::Outputs(&routes(&sends)), 0)?;
        default_gains(instance.version, engine, v.id, v.inner().out_channels, speakers_of(v.format, v.inner().out_channels), &mut sends);
        v.inner().sends = sends;
        Ok::<(), Error>(())
    };
    if instance.inside() {
        instance.after_pass(Box::new(move |engine, voices| {
            let _ = work(engine, voices);
        }));
        return S_OK;
    }
    match instance.between_passes(|engine, voices| work(engine, voices)) {
        Some(Ok(())) => S_OK,
        _ => E_INVALID_CALL,
    }
}

unsafe extern "system" fn set_chain(this: Raw, chain: *const EffectChain) -> i32 {
    // SAFETY: see `voice`.
    let v = unsafe { voice(this) };
    let instance = v.instance();
    if instance.inside() && !v.v7() {
        return E_INVALID_CALL;
    }
    let (rate, out_channels) = instance.locked(|| {
        let rate = if v.kind == Kind::Source { send_rate(v.sends()).unwrap_or(v.rate) } else { v.rate };
        (rate, v.inner().out_channels)
    });
    // SAFETY: see `voice`.
    let chain = match unsafe { Chain::take(instance.version, chain, v.details.channels, rate, instance.frames(rate)) } {
        // What comes out cannot change its channels under the matrices, but
        // 2.7 makes new ones.
        Ok(chain) if chain.channels == out_channels || v.v7() => chain,
        Ok(_) => return E_INVALID_CALL,
        Err(code) => return code,
    };
    let work = move |engine: &mut opos_xaudio::Engine| {
        let old = engine.effects(v.id, chain.effects)?;
        for (i, on) in chain.on.iter().enumerate() {
            let _ = engine.set(v.id, Set::Effect { index: i as u32, on: *on }, 0);
        }
        let inner = v.inner();
        if inner.asking > 0 {
            // SAFETY: `old` still has these effects.
            inner.replaced.extend(inner.slots.iter().map(|slot| unsafe { slot.hold() }));
        }
        inner.slots = chain.slots;
        if chain.channels != inner.out_channels {
            inner.out_channels = chain.channels;
            inner.channel_volumes = vec![1.0; chain.channels as usize];
            default_gains(instance.version, engine, v.id, chain.channels, speakers_of(v.format, chain.channels), &mut inner.sends);
        }
        Ok::<_, Error>(old)
    };
    if instance.inside() {
        instance.after_pass(Box::new(move |engine, _| drop(work(engine))));
        return S_OK;
    }
    // The effects that were there end after the locks are given up.
    match instance.between_passes(|engine, _| work(engine)) {
        Some(Ok(_old)) => S_OK,
        _ => E_INVALID_CALL,
    }
}

unsafe extern "system" fn enable(this: Raw, index: u32, operation: u32) -> i32 {
    // SAFETY: see `voice`.
    unsafe { voice(this) }.set(Set::Effect { index, on: true }, operation, |_| ())
}

unsafe extern "system" fn disable(this: Raw, index: u32, operation: u32) -> i32 {
    // SAFETY: see `voice`.
    unsafe { voice(this) }.set(Set::Effect { index, on: false }, operation, |_| ())
}

unsafe extern "system" fn effect_state(this: Raw, index: u32, out: *mut i32) {
    // SAFETY: see `voice`.
    unsafe {
        let v = voice(this);
        let on = v.instance().with(|e, _| e.effect_on(v.id, index));
        if let Some(Some(on)) = on {
            give(out, on.into());
        }
    }
}

unsafe extern "system" fn set_parameters(this: Raw, index: u32, bytes: *const u8, len: u32, operation: u32) -> i32 {
    // SAFETY: see `voice`.
    let v = unsafe { voice(this) };
    if (bytes.is_null() || len == 0) && !v.v7() {
        return E_INVALID_CALL;
    }
    // SAFETY: as above; the program says how many bytes there are.
    let bytes = if bytes.is_null() { &[] } else { unsafe { slice::from_raw_parts(bytes, len as usize) } };
    v.set(Set::Parameters { index, bytes }, operation, |_| ())
}

/// Asks the effect at once, on the caller's thread.
unsafe extern "system" fn parameters(this: Raw, index: u32, out: *mut c_void, len: u32) -> i32 {
    // SAFETY: see `voice`.
    let v = unsafe { voice(this) };
    if (out.is_null() || len == 0) && !v.v7() {
        return E_INVALID_CALL;
    }
    // Another thread may give the voice other effects meanwhile: `asking`
    // makes it keep the ones that were there.
    let asked = v.instance().locked(|| {
        let inner = v.inner();
        let slot = inner.slots.get(index as usize)?;
        inner.asking += 1;
        Some(slot.parameters)
    });
    let Some(parameters) = asked else { return E_INVALID_CALL };
    if !parameters.is_null() {
        // SAFETY: IXAPOParameters, kept as said above.
        unsafe { (program::<XapoParametersTable>(parameters).get)(parameters, out, len) };
    }
    let replaced = v.instance().locked(|| {
        let inner = v.inner();
        inner.asking -= 1;
        if inner.asking == 0 { core::mem::take(&mut inner.replaced) } else { Vec::new() }
    });
    for effect in replaced {
        // SAFETY: the reference `set_chain` took.
        unsafe { release(effect) };
    }
    S_OK
}

/// A program's filter, if it is one: also of 2.7's programs, whose calls
/// succeed with any, only the right ones are heard.
unsafe fn read_filter(p: *const FilterParameters) -> Option<Filter> {
    if p.is_null() {
        return None;
    }
    // SAFETY: see `voice`.
    let FilterParameters { kind, frequency, one_over_q } = unsafe { p.read_unaligned() };
    // From the low-pass to the high-pass filter of one pole.
    let right = kind <= 5 && (0.0..=1.0).contains(&frequency) && one_over_q > 0.0 && one_over_q <= 1.5;
    right.then_some(Filter { kind, frequency, one_over_q })
}

/// What a getter tells of a filter: the one the last pass used.
fn filter_out(v: &Voice, f: Filter) -> FilterParameters {
    // Before the first pass that is the engine's own, of a kind 2.7 lacks.
    let f = if v.v7() && f.kind > HIGHEST_KIND_7 { LOW_PASS } else { f };
    FilterParameters { kind: f.kind, frequency: f.frequency, one_over_q: f.one_over_q }
}

unsafe extern "system" fn set_filter(this: Raw, p: *const FilterParameters, operation: u32) -> i32 {
    // SAFETY: see `voice`.
    let (v, filter) = unsafe { (voice(this), read_filter(p)) };
    match filter {
        Some(f) if v.details.active_flags & abi::VOICE_USEFILTER != 0 => v.set(Set::Filter(f), operation, |_| ()),
        _ => v.answer(None),
    }
}

unsafe extern "system" fn filter(this: Raw, out: *mut FilterParameters) {
    // SAFETY: see `voice`.
    unsafe {
        let v = voice(this);
        if v.details.active_flags & abi::VOICE_USEFILTER != 0
            && let Some(Some(f)) = v.instance().with(|e, _| e.filter(v.id))
        {
            give(out, filter_out(v, f));
        }
    }
}

/// The send of `v` to `to`, or its only one if `to` is null.
fn send_to(v: &Voice, to: Raw) -> Option<&mut Sent> {
    let sends = &mut v.inner().sends;
    if to.is_null() && sends.len() == 1 { sends.first_mut() } else { sends.iter_mut().find(|s| s.to.cast() == to) }
}

unsafe extern "system" fn set_output_filter(this: Raw, to: Raw, p: *const FilterParameters, operation: u32) -> i32 {
    // SAFETY: see `voice`.
    let (v, filter) = unsafe { (voice(this), read_filter(p)) };
    let Some(filter) = filter.filter(|_| operation != abi::INVALID_OPSET || v.v7()) else { return v.answer(None) };
    v.answer(v.instance().with(|engine, _| {
        let send = send_to(v, to).filter(|s| s.filtered()).ok_or(Error::Invalid)?;
        engine.set(v.id, Set::OutputFilter(send.target().id, filter), operation)
    }))
}

unsafe extern "system" fn output_filter(this: Raw, to: Raw, out: *mut FilterParameters) {
    // SAFETY: see `voice`.
    unsafe {
        let v = voice(this);
        let found = v.instance().with(|e, _| send_to(v, to).filter(|s| s.filtered()).and_then(|s| e.output_filter(v.id, Some(s.target().id))));
        if let Some(Some(f)) = found {
            give(out, filter_out(v, f));
        }
    }
}

unsafe extern "system" fn set_volume(this: Raw, volume: f32, operation: u32) -> i32 {
    // SAFETY: see `voice`.
    let v = unsafe { voice(this) };
    if !(-abi::MAX_VOLUME..=abi::MAX_VOLUME).contains(&volume) && !v.v7() {
        return E_INVALID_CALL;
    }
    v.set(Set::Volume(volume), operation, |inner| inner.volume = volume)
}

unsafe extern "system" fn volume(this: Raw, out: *mut f32) {
    // SAFETY: see `voice`.
    unsafe {
        let v = voice(this);
        give(out, v.instance().locked(|| v.inner().volume));
    }
}

unsafe extern "system" fn set_channels(this: Raw, count: u32, volumes: *const f32, operation: u32) -> i32 {
    // SAFETY: see `voice`.
    let v = unsafe { voice(this) };
    let mut all = v.instance().locked(|| v.inner().channel_volumes.clone());
    let right = !volumes.is_null() && count as usize == all.len() && v.kind != Kind::Master;
    if !right && !v.v7() {
        return E_INVALID_CALL;
    }
    // 2.7 takes as many as are given.
    let given = if volumes.is_null() { 0 } else { all.len().min(count as usize) };
    // SAFETY: as above.
    all[..given].copy_from_slice(unsafe { floats(volumes, given) });
    v.set(Set::Channels(&all), operation, |inner| inner.channel_volumes.copy_from_slice(&all))
}

unsafe extern "system" fn channels(this: Raw, count: u32, out: *mut f32) {
    // SAFETY: see `voice`.
    let v = unsafe { voice(this) };
    let all = v.instance().locked(|| v.inner().channel_volumes.clone());
    let right = count as usize == all.len() && v.kind != Kind::Master || v.v7();
    if right && !out.is_null() {
        // SAFETY: as above.
        unsafe { out.copy_from_nonoverlapping(all.as_ptr(), all.len().min(count as usize)) };
    }
}

unsafe extern "system" fn set_matrix(this: Raw, to: Raw, from: u32, into: u32, gains: *const f32, operation: u32) -> i32 {
    // SAFETY: see `voice`.
    let v = unsafe { voice(this) };
    if gains.is_null() || operation == abi::INVALID_OPSET && !v.v7() {
        return E_INVALID_CALL;
    }
    v.answer(v.instance().with(|engine, _| {
        let channels = v.inner().out_channels;
        let send = send_to(v, to).ok_or(Error::Invalid)?;
        let target = send.target();
        let (id, rows) = (target.id, target.details.channels);
        // Fewer rows than there are change the first ones only. 2.7 does
        // not look at the counts.
        if (from != channels || into > rows) && !v.v7() {
            return Err(Error::Invalid);
        }
        let given = send.gains.len().min(from as usize * into as usize);
        // SAFETY: as above: the program's array has that many.
        send.gains[..given].copy_from_slice(unsafe { floats(gains, given) });
        engine.set(v.id, Set::Matrix { to: Some(id), from: channels, into: rows, gains: &send.gains }, operation)
    }))
}

unsafe extern "system" fn matrix(this: Raw, to: Raw, from: u32, into: u32, out: *mut f32) {
    if out.is_null() {
        return;
    }
    // SAFETY: see `voice`.
    let v = unsafe { voice(this) };
    v.instance().locked(|| {
        let channels = v.inner().out_channels;
        let Some(send) = send_to(v, to) else { return };
        if from == channels && into == send.target().details.channels || v.v7() {
            let wanted = send.gains.len().min(from as usize * into as usize);
            // SAFETY: the program's array, which has that many.
            unsafe { out.copy_from_nonoverlapping(send.gains.as_ptr(), wanted) };
        }
    });
}

unsafe extern "system" fn destroy(this: Raw) {
    // SAFETY: see `voice`.
    let v = unsafe { voice(this) };
    let (instance, voice) = (v.instance(), this.cast::<Voice>());
    // On the mixing thread the call is ignored.
    if !instance.inside() {
        instance.destroy_voice(voice);
    }
}

// ------------------------------------------------------------ source ----

unsafe extern "system" fn start(this: Raw, flags: u32, operation: u32) -> i32 {
    // SAFETY: see `voice`.
    let v = unsafe { voice(this) };
    if flags != 0 && !v.v7() {
        return E_INVALID_CALL;
    }
    v.set(Set::Start, operation, |_| ())
}

unsafe extern "system" fn stop(this: Raw, flags: u32, operation: u32) -> i32 {
    // SAFETY: see `voice`.
    let v = unsafe { voice(this) };
    if flags & !abi::PLAY_TAILS != 0 && !v.v7() {
        return E_INVALID_CALL;
    }
    v.set(Set::Stop { tails: flags & abi::PLAY_TAILS != 0 }, operation, |_| ())
}

unsafe extern "system" fn submit(this: Raw, buffer: *const SourceBuffer, wma: *const c_void) -> i32 {
    // SAFETY: see `voice`.
    unsafe {
        let v = voice(this);
        // The second argument is for xWMA, whose voices are refused.
        if buffer.is_null() || !wma.is_null() && !v.v7() {
            return E_INVALID_CALL;
        }
        v.submit(&buffer.read_unaligned()).err().unwrap_or(S_OK)
    }
}

unsafe extern "system" fn flush(this: Raw) -> i32 {
    // SAFETY: see `voice`.
    let v = unsafe { voice(this) };
    v.instance().flush(v.id);
    S_OK
}

unsafe extern "system" fn discontinuity(this: Raw) -> i32 {
    // SAFETY: see `voice`.
    let v = unsafe { voice(this) };
    v.answer(v.instance().with(|e, _| e.end_of_stream(v.id)))
}

unsafe extern "system" fn exit_loop(this: Raw, operation: u32) -> i32 {
    // SAFETY: see `voice`.
    unsafe { voice(this) }.set(Set::ExitLoop, operation, |_| ())
}

unsafe extern "system" fn state(this: Raw, out: *mut VoiceState, flags: u32) {
    // SAFETY: see `voice`.
    let v = unsafe { voice(this) };
    let flags = if v.v7() { 0 } else { flags };
    if out.is_null() || flags & !abi::VOICE_NOSAMPLESPLAYED != 0 {
        return;
    }
    let state = v.instance().with(|e, _| e.state(v.id).map(|(token, queued, played)| (Voice::context(token), queued, v.decoded(played))));
    if let Some(Some((context, queued, played))) = state {
        // SAFETY: as above; a packed structure's fields by their addresses.
        unsafe {
            (&raw mut (*out).context).write_unaligned(context);
            (&raw mut (*out).queued).write_unaligned(queued);
            if flags == 0 {
                (&raw mut (*out).played).write_unaligned(played);
            }
        }
    }
}

unsafe extern "system" fn set_ratio(this: Raw, ratio: f32, operation: u32) -> i32 {
    // SAFETY: see `voice`.
    let v = unsafe { voice(this) };
    if v.fixed_rate() {
        return v.answer(None);
    }
    v.set(Set::Ratio(ratio), operation, |_| ())
}

unsafe extern "system" fn ratio(this: Raw, out: *mut f32) {
    // SAFETY: see `voice`.
    unsafe {
        let v = voice(this);
        if let Some(Some(ratio)) = v.instance().with(|e, _| e.ratio(v.id)).filter(|_| !v.fixed_rate()) {
            give(out, ratio);
        }
    }
}

unsafe extern "system" fn set_rate(this: Raw, rate: u32) -> i32 {
    // SAFETY: see `voice`.
    let v = unsafe { voice(this) };
    if (!(abi::MIN_RATE..=abi::MAX_RATE).contains(&rate) || v.fixed_rate()) && !v.v7() {
        return E_INVALID_CALL;
    }
    v.answer(v.instance().with(|engine, _| {
        let done = engine.source_rate(v.id, rate.clamp(abi::MIN_RATE, abi::MAX_RATE), v.v7());
        // 2.7 tells it of a voice without pitch as well.
        if done.is_ok() || v.v7() {
            v.inner().source_rate = rate;
        }
        done
    }))
}

// ------------------------------------------------------------ master ----

unsafe extern "system" fn mask(this: Raw, out: *mut u32) -> i32 {
    if out.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: see `voice`.
    unsafe { give(out, speakers(Version::V9, voice(this).details.channels)) };
    S_OK
}
