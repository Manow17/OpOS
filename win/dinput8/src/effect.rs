//! Force feedback: IDirectInputEffect, the calls of a device that deal with
//! effects, and the thread that plays them on a controller's two motors.
//!
//! The states and results are those Microsoft documents (nothing here could
//! be measured: the PC had no force feedback device). Constant, ramp and
//! periodic forces are supported; conditions (springs and so on), which
//! need motors that know where the stick is, and custom forces are not, and
//! neither are trigger buttons and sample periods, which EnumEffects says
//! and which are kept but not used, as documented.
//!
//! An effect is *downloaded* when the motors may play it: `Entry::loaded`
//! is the copy of its parameters that they do. Any parameter can change
//! while the effect plays, so DI_EFFECTRESTARTED is never needed.
//!
//! Locks: nothing here calls [`Shared`] while [`Effects`] is locked. The
//! motors are, so that what is sent to them stays in order.

use crate::{Alive, check_version};
use crate::abi::*;
use crate::device::Shared;
use crate::sync::Lock;
use crate::sys;
use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::ffi::c_void;
use core::mem::offset_of;
use core::ptr::null_mut;
use core::sync::atomic::{AtomicU32, Ordering};
use opos_com::{Face, Guid, Head, UNKNOWN, Unknown, guid};
use opos_dinput::force::{self, CIRCLE, Direction, Effect, Envelope, FULL, Force, System, Wave};
use opos_dinput::object::FFACTUATOR;

/// How often the motors are told what to do.
pub const PERIOD_MS: u32 = 10;

const IID_EFFECT: Guid = guid("E7E1F7C0-88D2-11D0-9AD0-00A0C9A06E35");

const DI_DOWNLOADSKIPPED: i32 = 3;
const DI_TRUNCATED: i32 = 8;
const DIERR_MOREDATA: i32 = 0x8004_0202_u32 as i32;
const DIERR_NOTDOWNLOADED: i32 = 0x8004_0203_u32 as i32;
const DIERR_INCOMPLETEEFFECT: i32 = 0x8004_0206_u32 as i32;
const DIERR_ALREADYINITIALIZED: i32 = 0x8007_04DF_u32 as i32;

/// DIEFT_*: what an effect is, and what can be done with it.
const CONSTANT: u32 = 1;
const RAMP: u32 = 2;
const PERIODIC: u32 = 3;
const FFATTACK: u32 = 0x200;
const FFFADE: u32 = 0x400;
const STARTDELAY: u32 = 0x8000;

/// DIEFF_*: what the numbers of DIEFFECT's lists are.
const OBJECTIDS: u32 = 0x1;
const OBJECTOFFSETS: u32 = 0x2;
const CARTESIAN: u32 = 0x10;
const POLAR: u32 = 0x20;
const SPHERICAL: u32 = 0x40;

/// DIEP_*: parameters, and what to do with them.
const P_DURATION: u32 = 0x1;
const P_SAMPLEPERIOD: u32 = 0x2;
const P_GAIN: u32 = 0x4;
const P_TRIGGERBUTTON: u32 = 0x8;
const P_TRIGGERREPEAT: u32 = 0x10;
const P_AXES: u32 = 0x20;
const P_DIRECTION: u32 = 0x40;
const P_ENVELOPE: u32 = 0x80;
const P_TYPESPECIFIC: u32 = 0x100;
const P_STARTDELAY: u32 = 0x200;
const P_ALL: u32 = 0x3FF;
const P_ALL_DX5: u32 = 0x1FF;
const P_START: u32 = 0x2000_0000;
const P_NORESTART: u32 = 0x4000_0000;
const P_NODOWNLOAD: u32 = 0x8000_0000;

const NOTRIGGER: u32 = u32::MAX;
const INFINITE: u32 = u32::MAX;
/// DIES_SOLO, DIES_NODOWNLOAD, DIEGES_PLAYING.
const S_SOLO: u32 = 0x1;
const S_NODOWNLOAD: u32 = 0x8000_0000;
const PLAYING: u32 = 0x1;

/// DISFFC_*, the commands, and DIGFFS_*, the state.
const RESET: u32 = 0x1;
const STOPALL: u32 = 0x2;
const PAUSE: u32 = 0x4;
const CONTINUE: u32 = 0x8;
const SETACTUATORSON: u32 = 0x10;
const SETACTUATORSOFF: u32 = 0x20;
const IS_EMPTY: u32 = 0x1;
const IS_STOPPED: u32 = 0x2;
const IS_PAUSED: u32 = 0x4;
const IS_ACTUATORSON: u32 = 0x10;
const IS_ACTUATORSOFF: u32 = 0x20;
const IS_POWERON: u32 = 0x40;

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn Sleep(ms: u32);
    fn QueryPerformanceCounter(count: *mut i64) -> i32;
    fn QueryPerformanceFrequency(count: *mut i64) -> i32;
}

/// Microseconds since some moment.
fn now() -> u64 {
    let (mut count, mut second) = (0, 1);
    // SAFETY: two numbers to write.
    unsafe {
        QueryPerformanceCounter(&mut count);
        QueryPerformanceFrequency(&mut second);
    }
    let (count, second) = (count as u64, (second as u64).max(1));
    count / second * 1_000_000 + count % second * 1_000_000 / second
}

// --------------------------------------------------------- structures ----

/// DIEFFECT, its pointers as numbers; DirectX 5's ends before `delay`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Parameters {
    size: u32,
    flags: u32,
    duration: u32,
    sample_period: u32,
    gain: u32,
    trigger: u32,
    trigger_repeat: u32,
    /// Of `axes` and of `direction`.
    count: u32,
    axes: usize,
    direction: usize,
    envelope: usize,
    specific_size: u32,
    specific: usize,
    delay: u32,
}
const EFFECT_SIZE: u32 = size_of::<Parameters>() as u32;
const EFFECT_DX5: u32 = offset_of!(Parameters, delay) as u32;

/// DIENVELOPE.
#[repr(C)]
#[derive(Clone, Copy)]
struct DiEnvelope {
    size: u32,
    attack_level: u32,
    attack_time: u32,
    fade_level: u32,
    fade_time: u32,
}

/// DIEFFECTINFO.
#[repr(C)]
#[derive(Clone, Copy)]
struct EffectInfo<C: Text> {
    size: u32,
    guid: Guid,
    kind: u32,
    fixed: u32,
    dynamic: u32,
    name: [C; MAX_PATH],
}

/// DIENUMEFFECTSCALLBACK, which gets a DIEFFECTINFO, and
/// DIENUMCREATEDEFFECTOBJECTSCALLBACK, which gets an effect.
pub type InfoCallback = unsafe extern "system" fn(*const c_void, usize) -> i32;
pub type CreatedCallback = unsafe extern "system" fn(*mut c_void, usize) -> i32;

/// DIEFFESCAPE's size.
const ESCAPE_SIZE: u32 = 40;

const _: () = {
    assert!(EFFECT_SIZE == 80 && EFFECT_DX5 == 72);
    assert!(size_of::<EffectInfo<u8>>() == 292 && size_of::<EffectInfo<u16>>() == 552);
};

/// The effects there are.
struct Kind {
    guid: Guid,
    name: &'static str,
    /// DIEFT_*, and which wave if it is periodic.
    class: u32,
    wave: Wave,
}

const KINDS: [Kind; 7] = [
    kind(0x20, "Constant force", CONSTANT, Wave::Square),
    kind(0x21, "Ramp force", RAMP, Wave::Square),
    kind(0x22, "Square", PERIODIC, Wave::Square),
    kind(0x23, "Sine", PERIODIC, Wave::Sine),
    kind(0x24, "Triangle", PERIODIC, Wave::Triangle),
    kind(0x25, "Sawtooth up", PERIODIC, Wave::SawtoothUp),
    kind(0x26, "Sawtooth down", PERIODIC, Wave::SawtoothDown),
];

/// GUID_ConstantForce and its neighbours differ in one byte.
const fn kind(last: u32, name: &'static str, class: u32, wave: Wave) -> Kind {
    Kind { guid: Guid { a: 0x1354_1C00 | last, ..guid("00000000-8E33-11D0-9AD0-00A0C9A06E35") }, name, class, wave }
}

impl Kind {
    /// The kind a program names, if `guid` can be read.
    unsafe fn find(guid: *const Guid) -> Option<&'static Kind> {
        // SAFETY: null or the program's GUID.
        let guid = unsafe { guid.as_ref() }?;
        KINDS.iter().find(|k| k.guid == *guid)
    }

    fn info<C: Text>(&self) -> EffectInfo<C> {
        let fixed = P_ALL & !(P_SAMPLEPERIOD | P_TRIGGERBUTTON | P_TRIGGERREPEAT);
        EffectInfo {
            size: size_of::<EffectInfo<C>>() as u32,
            guid: self.guid,
            kind: self.class | FFATTACK | FFFADE | STARTDELAY,
            fixed,
            dynamic: fixed & !P_AXES,
            name: C::write(self.name),
        }
    }
}

// --------------------------------------------------------- parameters ----

/// An effect as the program describes it.
#[derive(Clone)]
struct Params {
    duration: u32,
    sample_period: u32,
    gain: u32,
    /// A button, by its place among the device's objects.
    trigger: Option<usize>,
    trigger_repeat: u32,
    /// Likewise.
    axes: Vec<usize>,
    direction: Option<Direction>,
    envelope: Option<Envelope>,
    force: Option<Force>,
    delay: u32,
}

impl Params {
    const NONE: Params =
        Params { duration: INFINITE, sample_period: 0, gain: FULL, trigger: None, trigger_repeat: INFINITE, axes: Vec::new(), direction: None, envelope: None, force: None, delay: 0 };

    /// What the motors play; None: something essential is missing.
    fn effect(&self) -> Option<Effect> {
        let duration = (self.duration != INFINITE).then_some(self.duration);
        self.direction?;
        Some(Effect { force: self.force?, duration, gain: self.gain, delay: self.delay, envelope: self.envelope })
    }

    /// Takes over the parameters that `flags` name. Ok(true): some were
    /// beyond what there is and are cut.
    ///
    /// # Safety
    /// The pointers in `e` that `flags` name are the program's.
    unsafe fn take(&mut self, device: &Shared, kind: &Kind, e: &Parameters, flags: u32) -> Result<bool, i32> {
        let mut cut = false;
        let mut level = |v: u32| {
            cut |= v > FULL;
            v.min(FULL)
        };
        if flags & P_DURATION != 0 {
            self.duration = e.duration;
        }
        if flags & P_SAMPLEPERIOD != 0 {
            self.sample_period = e.sample_period;
        }
        if flags & P_GAIN != 0 {
            self.gain = level(e.gain);
        }
        if flags & P_TRIGGERBUTTON != 0 {
            self.trigger = match e.trigger {
                NOTRIGGER => None,
                button => Some(device.find_object(objects_by(e.flags)?, button).filter(|&i| device.objects()[i].is_button()).ok_or(DIERR_INVALIDPARAM)?),
            };
        }
        if flags & P_TRIGGERREPEAT != 0 {
            self.trigger_repeat = e.trigger_repeat;
        }
        // Without axes the effect is incomplete, which is no error yet.
        if flags & P_AXES != 0 && (e.count != 0 || !self.axes.is_empty()) {
            // SAFETY: the program's list.
            let axes = unsafe { numbers::<u32>(e.axes, e.count) }?;
            let by = objects_by(e.flags)?;
            let actuator = |&axis: &u32| device.find_object(by, axis).filter(|&i| device.objects()[i].kind & FFACTUATOR != 0).ok_or(DIERR_INVALIDPARAM);
            let axes = axes.iter().map(actuator).collect::<Result<Vec<_>, _>>()?;
            if axes.iter().enumerate().any(|(n, axis)| axes[..n].contains(axis)) {
                return Err(DIERR_INVALIDPARAM);
            }
            if !self.axes.is_empty() && self.axes != axes {
                return Err(DIERR_ALREADYINITIALIZED);
            }
            self.axes = axes;
        }
        if flags & P_DIRECTION != 0 && (e.count != 0 || !self.axes.is_empty()) {
            // SAFETY: the program's list.
            let values = unsafe { numbers::<i32>(e.direction, e.count) }?;
            let system = match e.flags & (CARTESIAN | POLAR | SPHERICAL) {
                CARTESIAN => System::Cartesian,
                POLAR if values.len() == 2 => System::Polar,
                SPHERICAL => System::Spherical,
                _ => return Err(DIERR_INVALIDPARAM),
            };
            // (Of a controller only two axes can be named.)
            let values = match *values {
                [a] if self.axes.len() == 1 => [a, 0],
                [a, b] if self.axes.len() == 2 => [a, b],
                _ => return Err(DIERR_INVALIDPARAM),
            };
            self.direction = Some(Direction { system, values });
        }
        if flags & P_ENVELOPE != 0 {
            // SAFETY: null or the program's envelope.
            self.envelope = match unsafe { (e.envelope as *const DiEnvelope).as_ref() } {
                None => None,
                Some(v) if v.size != size_of::<DiEnvelope>() as u32 => return Err(DIERR_INVALIDPARAM),
                Some(v) => Some(Envelope { attack_level: level(v.attack_level), attack_time: v.attack_time, fade_level: level(v.fade_level), fade_time: v.fade_time }),
            };
        }
        if flags & P_TYPESPECIFIC != 0 && (e.specific != 0 || e.specific_size != 0) {
            // SAFETY: the program's structure, as long as it says.
            let v = unsafe { numbers::<i32>(e.specific, e.specific_size / 4) }?;
            let mut signed = |v: i32| level(v.unsigned_abs()) as i32 * v.signum();
            self.force = Some(match (kind.class, v) {
                _ if e.specific_size % 4 != 0 => return Err(DIERR_INVALIDPARAM),
                (CONSTANT, &[level]) => Force::Constant(signed(level)),
                (RAMP, &[from, to]) => Force::Ramp(signed(from), signed(to)),
                (PERIODIC, &[magnitude, offset, phase, period]) => {
                    let offset = signed(offset);
                    let (magnitude, phase) = (level(magnitude as u32), phase as u32);
                    cut |= phase >= CIRCLE;
                    Force::Periodic { wave: kind.wave, magnitude, offset, phase: phase % CIRCLE, period: period as u32 }
                }
                _ => return Err(DIERR_INVALIDPARAM),
            });
        }
        if flags & P_STARTDELAY != 0 {
            self.delay = e.delay;
        }
        Ok(cut)
    }

    /// Fills in the parts of `e` that `flags` name. Ok(DIERR_MOREDATA) if a
    /// list or structure of the program's was too small; `e` then says how
    /// large it must be.
    ///
    /// # Safety
    /// The pointers in `e` that `flags` name are the program's.
    unsafe fn give(&self, device: &Shared, e: &mut Parameters, flags: u32) -> Result<i32, i32> {
        let mut status = S_OK;
        let name = |i: usize| match objects_by(e.flags)? {
            DIPH_BYID => Ok(device.objects()[i].kind),
            _ => device.object_offset(i).ok_or(DIERR_INVALIDPARAM),
        };
        if flags & P_TRIGGERBUTTON != 0 {
            objects_by(e.flags)?;
            e.trigger = self.trigger.map_or(Ok(NOTRIGGER), name)?;
        }
        if flags & P_AXES != 0 {
            objects_by(e.flags)?;
            if e.count as usize >= self.axes.len() {
                let axes = self.axes.iter().map(|&i| name(i)).collect::<Result<Vec<u32>, _>>()?;
                // SAFETY: the program's list, large enough.
                unsafe { put(e.axes, &axes) }?;
            }
        }
        if flags & P_DIRECTION != 0 {
            let wanted = e.flags & (CARTESIAN | POLAR | SPHERICAL);
            if wanted == 0 {
                return Err(DIERR_INVALIDPARAM);
            }
            if let Some(direction) = self.direction {
                // As it was set, if the program takes that, else the first
                // that it does. One axis has no angles.
                let own = [(System::Cartesian, CARTESIAN), (System::Polar, POLAR), (System::Spherical, SPHERICAL)];
                let fits = |&&(system, flag): &&(System, u32)| wanted & flag != 0 && (system == direction.system || self.axes.len() == 2);
                let (system, flag) = *own.iter().filter(fits).max_by_key(|(system, _)| *system == direction.system).ok_or(DIERR_INVALIDPARAM)?;
                if e.count as usize >= self.axes.len() {
                    // SAFETY: the program's list, large enough.
                    unsafe { put(e.direction, &direction.to(system).values[..self.axes.len()]) }?;
                }
                e.flags = e.flags & !(CARTESIAN | POLAR | SPHERICAL) | flag;
            }
        }
        if flags & (P_AXES | P_DIRECTION) != 0 {
            if (e.count as usize) < self.axes.len() {
                status = DIERR_MOREDATA;
            }
            e.count = self.axes.len() as u32;
        }
        if flags & P_ENVELOPE != 0 {
            let place = e.envelope as *mut DiEnvelope;
            match self.envelope {
                None => e.envelope = 0,
                // SAFETY: null or the program's envelope.
                Some(v) => match unsafe { place.as_mut() } {
                    Some(to) if to.size == size_of::<DiEnvelope>() as u32 => {
                        *to = DiEnvelope { size: to.size, attack_level: v.attack_level, attack_time: v.attack_time, fade_level: v.fade_level, fade_time: v.fade_time };
                    }
                    _ => return Err(DIERR_INVALIDPARAM),
                },
            }
        }
        if flags & P_TYPESPECIFIC != 0 {
            let (numbers, len) = match self.force {
                None => ([0; 4], 0),
                Some(Force::Constant(level)) => ([level, 0, 0, 0], 1),
                Some(Force::Ramp(from, to)) => ([from, to, 0, 0], 2),
                Some(Force::Periodic { magnitude, offset, phase, period, .. }) => ([magnitude as i32, offset, phase as i32, period as i32], 4),
            };
            if e.specific_size as usize >= 4 * len {
                // SAFETY: the program's structure, large enough.
                unsafe { put(e.specific, &numbers[..len]) }?;
            } else {
                status = DIERR_MOREDATA;
            }
            e.specific_size = 4 * len as u32;
        }
        e.duration = if flags & P_DURATION != 0 { self.duration } else { e.duration };
        e.sample_period = if flags & P_SAMPLEPERIOD != 0 { self.sample_period } else { e.sample_period };
        e.gain = if flags & P_GAIN != 0 { self.gain } else { e.gain };
        e.trigger_repeat = if flags & P_TRIGGERREPEAT != 0 { self.trigger_repeat } else { e.trigger_repeat };
        e.delay = if flags & P_STARTDELAY != 0 { self.delay } else { e.delay };
        Ok(status)
    }
}

/// How DIEFFECT names objects: DIPH_BYID or DIPH_BYOFFSET.
fn objects_by(flags: u32) -> Result<u32, i32> {
    match flags & (OBJECTIDS | OBJECTOFFSETS) {
        OBJECTIDS => Ok(DIPH_BYID),
        OBJECTOFFSETS => Ok(DIPH_BYOFFSET),
        _ => Err(DIERR_INVALIDPARAM),
    }
}

/// A program's list of up to 32 numbers.
///
/// # Safety
/// `at` is 0 or points to `count` numbers.
unsafe fn numbers<'a, T>(at: usize, count: u32) -> Result<&'a [T], i32> {
    if at == 0 || count == 0 || count > 32 {
        return Err(DIERR_INVALIDPARAM);
    }
    // SAFETY: the caller's contract.
    Ok(unsafe { core::slice::from_raw_parts(at as *const T, count as usize) })
}

/// Writes a list where the program wants it.
///
/// # Safety
/// `at` is 0 or has room for `list`.
unsafe fn put<T: Copy>(at: usize, list: &[T]) -> Result<(), i32> {
    if list.is_empty() {
        return Ok(());
    }
    if at == 0 {
        return Err(DIERR_INVALIDPARAM);
    }
    // SAFETY: the caller's contract.
    unsafe { core::ptr::copy_nonoverlapping(list.as_ptr(), at as *mut T, list.len()) };
    Ok(())
}

/// A program's DIEFFECT with the parameters that `flags` name in it.
///
/// # Safety
/// `at` is null or a DIEFFECT as long as its first field says.
unsafe fn effect_at(at: *const Parameters, flags: u32) -> Result<Parameters, i32> {
    if at.is_null() {
        return Err(E_POINTER);
    }
    let mut e = Parameters::default();
    // SAFETY: the caller's contract; one of the two lengths there are.
    unsafe {
        let size = at.cast::<u32>().read();
        if size != EFFECT_SIZE && (size != EFFECT_DX5 || flags & P_STARTDELAY != 0) {
            return Err(DIERR_INVALIDPARAM);
        }
        core::ptr::copy_nonoverlapping(at.cast::<u8>(), (&raw mut e).cast(), size as usize);
    }
    Ok(e)
}

// ------------------------------------------------- a device's effects ----

/// All that a device knows of force feedback.
pub struct Effects(Lock<State>);

struct State {
    list: Vec<Entry>,
    /// Since when playing is paused (µs).
    paused: Option<u64>,
    /// The actuators are off: effects run, and nobody feels them.
    muted: bool,
    /// The thread runs.
    player: bool,
    /// What the motors were last told.
    sent: (u16, u16),
}

struct Entry {
    /// The address of the program's [`Object`], which takes the entry away
    /// before it ends.
    object: usize,
    kind: &'static Kind,
    params: Params,
    /// What the motors play of it; None: not downloaded.
    loaded: Option<Effect>,
    /// While it plays: since when (µs), and how often (None: for ever).
    play: Option<(u64, Option<u32>)>,
}

impl Entry {
    fn strength(&self, now: u64) -> Option<(u16, u16)> {
        let (start, iterations) = self.play?;
        self.loaded?.strength(now.saturating_sub(start), iterations)
    }
}

impl State {
    /// The moment that playing effects are at.
    fn time(&self) -> u64 {
        self.paused.unwrap_or_else(now)
    }

    fn stop_all(&mut self) {
        self.list.iter_mut().for_each(|e| e.play = None);
        self.paused = None;
    }

    /// All effects leave the device, which is as it was at first.
    fn reset(&mut self) {
        self.stop_all();
        self.list.iter_mut().for_each(|e| e.loaded = None);
        self.muted = false;
    }
}

impl Effects {
    pub const fn new() -> Effects {
        Effects(Lock::new(State { list: Vec::new(), paused: None, muted: false, player: false, sent: (0, 0) }))
    }
}

/// Tells the motors what the effects are now, if that is something new.
/// True if there is more to play: to the thread, that it goes on; to
/// others, that they have to start it.
fn turn(device: &Shared, thread: bool) -> bool {
    let (gain, motors) = (device.ff_gain(), device.motors());
    let mut state = device.effects.0.lock();
    let state = &mut *state;
    let now = state.time();
    let mut playing = Vec::new();
    for e in &mut state.list {
        match e.strength(now) {
            Some(strength) => playing.push(strength),
            None => e.play = None,
        }
    }
    let on = !playing.is_empty() && state.paused.is_none();
    let strength = if on && !state.muted { force::mix(playing, gain) } else { (0, 0) };
    if strength != state.sent {
        state.sent = strength;
        if let Some(motors) = motors {
            motors.rumble(strength.0, strength.1);
        }
    }
    if thread {
        state.player = on;
        on
    } else {
        // (Only the thread says that it ends: one that still sleeps goes on
        // with what is started meanwhile.)
        let start = on && !state.player;
        state.player |= on;
        start
    }
}

/// After any change: the motors feel it at once, and the thread runs if
/// there is something to play.
fn play(device: &Arc<Shared>) {
    if turn(device, false) {
        let held = Arc::into_raw(device.clone());
        if !sys::thread(player, held as usize) {
            // SAFETY: no thread has it: ours again.
            drop(unsafe { Arc::from_raw(held) });
            {
                let mut state = device.effects.0.lock();
                state.stop_all();
                state.player = false;
            }
            turn(device, false);
        }
    }
}

unsafe extern "system" fn player(device: usize) -> u32 {
    {
        // SAFETY: the reference `play` gave this thread.
        let device = unsafe { Arc::from_raw(device as *const Shared) };
        loop {
            // Nothing plays for a window that is not in front any more.
            device.check_front();
            if !turn(&device, true) {
                break;
            }
            // SAFETY: a plain call.
            unsafe { Sleep(PERIOD_MS) };
        }
    }
    sys::end_thread()
}

/// The device is not acquired any more: the motors stop before this
/// returns, and no effect is on the device.
pub fn stop_all(device: &Arc<Shared>) {
    device.effects.0.lock().reset();
    turn(device, false);
}

/// SendForceFeedbackCommand.
pub fn command(device: &Arc<Shared>, command: u32) -> i32 {
    if !matches!(command, RESET | STOPALL | PAUSE | CONTINUE | SETACTUATORSON | SETACTUATORSOFF) {
        return DIERR_INVALIDPARAM;
    }
    if let Err(e) = ready(device) {
        return e;
    }
    {
        let mut state = device.effects.0.lock();
        match command {
            // (Documented with the actuators off afterwards. HID's own reset
            // turns them on, and programs send it first and expect to feel
            // what comes next.)
            RESET => state.reset(),
            STOPALL => state.stop_all(),
            PAUSE => state.paused = Some(state.time()),
            CONTINUE => {
                let Some(since) = state.paused.take() else { return DIERR_INVALIDPARAM };
                let gone = now().saturating_sub(since);
                state.list.iter_mut().filter_map(|e| e.play.as_mut()).for_each(|(start, _)| *start += gone);
            }
            _ => state.muted = command == SETACTUATORSOFF,
        }
    }
    play(device);
    S_OK
}

/// GetForceFeedbackState.
///
/// # Safety
/// `out` is null or takes a number.
pub unsafe fn state(device: &Arc<Shared>, out: *mut u32) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    // SAFETY: the caller's contract.
    unsafe { *out = 0 };
    if let Err(e) = ready(device) {
        return e;
    }
    let state = device.effects.0.lock();
    let time = state.time();
    let playing = state.list.iter().any(|e| e.strength(time).is_some());
    let mut flags = IS_POWERON | if state.muted { IS_ACTUATORSOFF } else { IS_ACTUATORSON };
    if state.list.iter().all(|e| e.loaded.is_none()) {
        flags |= IS_EMPTY;
    }
    match state.paused {
        Some(_) => flags |= IS_PAUSED,
        None if !playing => flags |= IS_STOPPED,
        None => {}
    }
    // SAFETY: the caller's contract.
    unsafe { *out = flags };
    S_OK
}

/// Whether the device can be told anything: it has motors and is acquired
/// for this program alone, whose window is still in front if it must be.
fn ready(device: &Arc<Shared>) -> Result<(), i32> {
    device.check_front();
    if device.motors().is_none() {
        Err(DIERR_UNSUPPORTED)
    } else if !device.exclusive_acquired() {
        Err(DIERR_NOTEXCLUSIVEACQUIRED)
    } else {
        Ok(())
    }
}

/// EnumEffects, A or W.
///
/// # Safety
/// `callback` is null or the program's callback, which takes `context`.
pub unsafe fn enum_effects<C: Text>(device: &Shared, callback: Option<InfoCallback>, context: usize, class: u32) -> i32 {
    let Some(callback) = callback else { return DIERR_INVALIDPARAM };
    if device.motors().is_some() {
        let class = class & 0xFF;
        for kind in KINDS.iter().filter(|k| class == 0 || k.class == class) {
            let info = kind.info::<C>();
            // SAFETY: the program's callback.
            if unsafe { callback((&raw const info).cast(), context) } == 0 {
                break; // DIENUM_STOP
            }
        }
    }
    S_OK
}

/// GetEffectInfo, A or W.
///
/// # Safety
/// `info` is null or a DIEFFECTINFO as long as its first field says, `guid`
/// null or a GUID.
pub unsafe fn effect_info<C: Text>(device: &Shared, info: *mut c_void, guid: *const Guid) -> i32 {
    if info.is_null() {
        return E_POINTER;
    }
    // SAFETY: the caller's contract.
    unsafe {
        if info.cast::<u32>().read() != size_of::<EffectInfo<C>>() as u32 {
            return DIERR_INVALIDPARAM;
        }
        match Kind::find(guid) {
            Some(kind) if device.motors().is_some() => info.cast::<EffectInfo<C>>().write(kind.info()),
            _ => return DIERR_DEVICENOTREG,
        }
    }
    S_OK
}

/// EnumCreatedEffectObjects.
///
/// # Safety
/// `callback` is null or the program's callback, which takes `context`.
pub unsafe fn enum_created(device: &Shared, callback: Option<CreatedCallback>, context: usize, flags: u32) -> i32 {
    let Some(callback) = callback.filter(|_| flags == 0) else { return DIERR_INVALIDPARAM };
    // With a reference on each, so that the callback may release its own;
    // not those whose last one is going right now.
    let held: Vec<*const Object> = {
        let state = device.effects.0.lock();
        let live = |object: &*const Object| {
            // SAFETY: an object is on the list for as long as it exists.
            let refs = unsafe { &(**object).head.refs };
            refs.try_update(Ordering::Relaxed, Ordering::Relaxed, |n| (n != 0).then_some(n + 1)).is_ok()
        };
        state.list.iter().map(|e| e.object as *const Object).filter(live).collect()
    };
    let mut on = true;
    for object in held {
        // SAFETY: we hold a reference, which we give back.
        unsafe {
            let face = (&raw const (*object).face).cast_mut().cast();
            on = on && callback(face, context) != 0;
            opos_com::release(face);
        }
    }
    S_OK
}

/// CreateEffect.
///
/// # Safety
/// `kind` is null or a GUID, `e` null or a DIEFFECT, `out` null or takes a
/// pointer.
pub unsafe fn create(device: &Arc<Shared>, kind: *const Guid, e: *const Parameters, out: *mut *mut c_void, outer: *mut c_void) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    // SAFETY: the caller's contract.
    unsafe { *out = null_mut() };
    if device.motors().is_none() {
        return DIERR_UNSUPPORTED;
    }
    if !outer.is_null() {
        return DIERR_NOAGGREGATION;
    }
    if kind.is_null() {
        return E_POINTER;
    }
    // SAFETY: the caller's contract.
    let Some(kind) = (unsafe { Kind::find(kind) }) else { return DIERR_DEVICENOTREG };
    let object = Box::into_raw(Box::new(Object { head: Head { refs: AtomicU32::new(1), kind: &OBJECT }, face: Face { table: &TABLE, object: null_mut() }, device: device.clone(), _alive: Alive::new() }));
    // SAFETY: the new object, which nobody else knows; the caller's
    // pointers.
    unsafe {
        (*object).face.object = object.cast();
        device.effects.0.lock().list.push(Entry { object: object as usize, kind, params: Params::NONE, loaded: None, play: None });
        let face = (&raw mut (*object).face).cast();
        if !e.is_null() {
            let all = if e.cast::<u32>().read() == EFFECT_DX5 { P_ALL_DX5 } else { P_ALL };
            match (*object).set(e, all) {
                // An incomplete effect exists too.
                Ok(_) | Err(DIERR_INCOMPLETEEFFECT) => {}
                Err(error) => {
                    opos_com::release(face);
                    return error;
                }
            }
        }
        *out = face;
    }
    S_OK
}

// ------------------------------------------------- IDirectInputEffect ----

/// The program's effect. All that it is lies in the device's [`Effects`].
#[repr(C)]
struct Object {
    head: Head,
    face: Face<Table>,
    device: Arc<Shared>,
    _alive: Alive,
}

static OBJECT: opos_com::Kind = opos_com::Kind { faces: &[(IID_EFFECT, offset_of!(Object, face))], destroy };

/// IDirectInputEffect's functions, in dinput.h's order.
#[repr(C)]
struct Table {
    unknown: Unknown,
    initialize: unsafe extern "system" fn(*mut c_void, usize, u32, *const Guid) -> i32,
    get_guid: unsafe extern "system" fn(*mut c_void, *mut Guid) -> i32,
    get_parameters: unsafe extern "system" fn(*mut c_void, *mut Parameters, u32) -> i32,
    set_parameters: unsafe extern "system" fn(*mut c_void, *const Parameters, u32) -> i32,
    start: unsafe extern "system" fn(*mut c_void, u32, u32) -> i32,
    stop: unsafe extern "system" fn(*mut c_void) -> i32,
    get_status: unsafe extern "system" fn(*mut c_void, *mut u32) -> i32,
    download: unsafe extern "system" fn(*mut c_void) -> i32,
    unload: unsafe extern "system" fn(*mut c_void) -> i32,
    escape: unsafe extern "system" fn(*mut c_void, *mut u32) -> i32,
}

static TABLE: Table = Table { unknown: UNKNOWN, initialize, get_guid, get_parameters, set_parameters, start, stop, get_status, download, unload, escape };

unsafe fn destroy(head: *mut Head) {
    // SAFETY: the last reference is gone: the box `create` made.
    let object = unsafe { Box::from_raw(head.cast::<Object>()) };
    object.device.effects.0.lock().list.retain(|e| e.object != head as usize);
    turn(&object.device, false);
}

/// The object behind an interface pointer.
///
/// # Safety
/// `this` is an IDirectInputEffect that the caller holds.
unsafe fn object<'a>(this: *mut c_void) -> &'a Object {
    // SAFETY: its face, which knows the object.
    unsafe { &*(*this.cast::<Face<Table>>()).object.cast::<Object>() }
}

fn status(result: Result<i32, i32>) -> i32 {
    result.unwrap_or_else(|e| e)
}

impl Object {
    /// `f` on this effect's entry, with the device's effects locked.
    fn entry<R>(&self, f: impl FnOnce(&mut Entry) -> R) -> Result<R, i32> {
        let mut state = self.device.effects.0.lock();
        let me = self as *const Object as usize;
        // (It is always there.)
        state.list.iter_mut().find(|e| e.object == me).map(f).ok_or(DIERR_NOTINITIALIZED)
    }

    /// SetParameters.
    ///
    /// # Safety
    /// `e` is null or the program's DIEFFECT.
    unsafe fn set(&self, e: *const Parameters, flags: u32) -> Result<i32, i32> {
        let known = P_ALL | P_START | P_NORESTART | P_NODOWNLOAD;
        if flags & !known != 0 || flags & (P_START | P_NODOWNLOAD) == P_START | P_NODOWNLOAD {
            return Err(DIERR_INVALIDPARAM);
        }
        // SAFETY: the caller's contract.
        let e = unsafe { effect_at(e, flags) }?;
        let (kind, mut params) = self.entry(|entry| (entry.kind, entry.params.clone()))?;
        // SAFETY: the caller's contract.
        let cut = unsafe { params.take(&self.device, kind, &e, flags) }?;
        let effect = params.effect();
        self.entry(|entry| entry.params = params)?;
        if flags & P_NODOWNLOAD != 0 || !self.device.exclusive_acquired() {
            return Ok(DI_DOWNLOADSKIPPED);
        }
        let effect = effect.ok_or(DIERR_INCOMPLETEEFFECT)?;
        self.entry(|entry| entry.loaded = Some(effect))?;
        if flags & P_START != 0 {
            return self.start(1, 0).map(|_| if cut { DI_TRUNCATED } else { S_OK });
        }
        play(&self.device);
        Ok(if cut { DI_TRUNCATED } else { S_OK })
    }

    fn start(&self, iterations: u32, flags: u32) -> Result<i32, i32> {
        if flags & !(S_SOLO | S_NODOWNLOAD) != 0 {
            return Err(DIERR_INVALIDPARAM);
        }
        ready(&self.device)?;
        if flags & S_NODOWNLOAD == 0 {
            self.load()?;
        }
        {
            let me = self as *const Object as usize;
            let mut state = self.device.effects.0.lock();
            // (Started while the device is paused, it plays once that ends.)
            let now = state.time();
            let mut started = Err(DIERR_NOTDOWNLOADED);
            if state.list.iter().any(|e| e.object == me && e.loaded.is_some()) {
                started = Ok(S_OK);
                for e in &mut state.list {
                    if e.object == me {
                        e.play = Some((now, (iterations != INFINITE).then_some(iterations)));
                    } else if flags & S_SOLO != 0 {
                        e.play = None;
                    }
                }
            }
            started?;
        }
        play(&self.device);
        Ok(S_OK)
    }

    /// Puts the parameters on the device; DI_NOEFFECT: they are there.
    fn load(&self) -> Result<i32, i32> {
        self.entry(|e| {
            let effect = e.params.effect().ok_or(DIERR_INCOMPLETEEFFECT)?;
            Ok(if e.loaded.replace(effect) == Some(effect) { DI_NOEFFECT } else { S_OK })
        })?
    }

    fn stop(&self, unload: bool) -> Result<i32, i32> {
        ready(&self.device)?;
        self.entry(|e| {
            e.play = None;
            if unload {
                e.loaded = None;
            }
        })?;
        turn(&self.device, false);
        Ok(S_OK)
    }
}

/// A new kind for the effect, and no parameters.
unsafe extern "system" fn initialize(this: *mut c_void, module: usize, version: u32, kind: *const Guid) -> i32 {
    // SAFETY: the program's effect and GUID.
    let (this, found) = unsafe { (object(this), Kind::find(kind)) };
    let checked = check_version(module, version);
    if checked != S_OK {
        return checked;
    }
    if kind.is_null() {
        return E_POINTER;
    }
    let Some(kind) = found else { return DIERR_DEVICENOTREG };
    let done = this.entry(|e| *e = Entry { object: e.object, kind, params: Params::NONE, loaded: None, play: None });
    turn(&this.device, false);
    status(done.map(|()| S_OK))
}

unsafe extern "system" fn get_guid(this: *mut c_void, out: *mut Guid) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    // SAFETY: the program's effect and a place for a GUID.
    status(unsafe { object(this).entry(|e| *out = e.kind.guid) }.map(|()| S_OK))
}

unsafe extern "system" fn get_parameters(this: *mut c_void, out: *mut Parameters, flags: u32) -> i32 {
    if flags & !P_ALL != 0 {
        return DIERR_INVALIDPARAM;
    }
    let give = || {
        // SAFETY: the program's effect and DIEFFECT, which is written as
        // long as it says it is.
        unsafe {
            let this = object(this);
            let mut e = effect_at(out, flags)?;
            let params = this.entry(|e| e.params.clone())?;
            let status = params.give(&this.device, &mut e, flags)?;
            core::ptr::copy_nonoverlapping((&raw const e).cast::<u8>(), out.cast(), e.size as usize);
            Ok(status)
        }
    };
    status(give())
}

unsafe extern "system" fn set_parameters(this: *mut c_void, e: *const Parameters, flags: u32) -> i32 {
    // SAFETY: the program's effect and DIEFFECT.
    status(unsafe { object(this).set(e, flags) })
}

unsafe extern "system" fn start(this: *mut c_void, iterations: u32, flags: u32) -> i32 {
    // SAFETY: the program's effect.
    status(unsafe { object(this) }.start(iterations, flags))
}

unsafe extern "system" fn stop(this: *mut c_void) -> i32 {
    // SAFETY: the program's effect.
    status(unsafe { object(this) }.stop(false))
}

unsafe extern "system" fn get_status(this: *mut c_void, out: *mut u32) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    // SAFETY: the program's effect.
    let this = unsafe { object(this) };
    let time = this.device.effects.0.lock().time();
    let playing = this.entry(|e| e.strength(time).is_some());
    // SAFETY: a place for a number.
    status(playing.map(|on| unsafe { *out = if on { PLAYING } else { 0 } }).map(|()| S_OK))
}

unsafe extern "system" fn download(this: *mut c_void) -> i32 {
    // SAFETY: the program's effect.
    let this = unsafe { object(this) };
    let loaded = ready(&this.device).and_then(|()| this.load());
    turn(&this.device, false);
    status(loaded)
}

unsafe extern "system" fn unload(this: *mut c_void) -> i32 {
    // SAFETY: the program's effect.
    status(unsafe { object(this) }.stop(true))
}

/// No controller has commands of its own.
unsafe extern "system" fn escape(_this: *mut c_void, command: *mut u32) -> i32 {
    // SAFETY: null or the program's DIEFFESCAPE, which begins with its size.
    match unsafe { command.as_ref() } {
        None => E_POINTER,
        Some(&ESCAPE_SIZE) => DIERR_UNSUPPORTED,
        Some(_) => DIERR_INVALIDPARAM,
    }
}
