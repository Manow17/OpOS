//! A program's effects (XAPOs) in a voice's chain: asked, locked, run and let
//! go in the order in which Windows does it.

use crate::abi::{self, BUFFER_SILENT, BUFFER_VALID, E_INVALID_CALL, E_XAPO_CREATION_FAILED, EffectChain, Extensible, LockParameters, ProcessParameters, Registration, TAG_EXTENSIBLE, TAG_FLOAT, WaveFormat, XapoParametersTable, XapoTable, subtype, table};
use crate::instance::Version;
use crate::matrix::speakers;
use alloc::boxed::Box;
use alloc::vec::Vec;
use core::ffi::c_void;
use core::ptr::null_mut;
use opos_com::{Guid, Unknown};
use opos_xaudio::Effect;

/// A program's effect in a chain. It has a reference to each interface.
struct Program {
    xapo: *mut c_void,
    /// IXAPOParameters, or null.
    parameters: *mut c_void,
    channels: (u32, u32),
    /// The speakers of what comes in and goes out.
    masks: (u32, u32),
    in_place: bool,
    /// What it is locked for: the rate and the most frames.
    locked: Option<(u32, u32)>,
    /// Aligned to 16 bytes, as effects are promised.
    input: Vec<[f32; 4]>,
    output: Vec<[f32; 4]>,
}

/// What a voice keeps of an effect, to ask it things itself.
#[derive(Clone, Copy)]
pub struct Slot {
    xapo: *mut c_void,
    /// IXAPOParameters, or null.
    pub parameters: *mut c_void,
}

impl Slot {
    /// The effect's IXAPOParameters with a reference more, or null.
    ///
    /// # Safety
    /// The effect is still in its chain.
    pub unsafe fn hold(&self) -> *mut c_void {
        if !self.parameters.is_null() {
            // SAFETY: the caller's contract.
            unsafe { (table::<Unknown>(self.parameters).add_ref)(self.parameters) };
        }
        self.parameters
    }

    /// IXAPO::Reset, which Windows calls only when the engine ends.
    ///
    /// # Safety
    /// The effect is still in its chain, and no pass runs.
    pub unsafe fn reset(&self) {
        // SAFETY: the caller's contract.
        unsafe { (table::<XapoTable>(self.xapo).reset)(self.xapo) };
    }
}

/// The effects of a chain, locked and ready.
pub struct Chain {
    pub effects: Vec<Box<dyn Effect>>,
    pub slots: Vec<Slot>,
    /// Whether each starts switched on.
    pub on: Vec<bool>,
    /// Channels after the last one.
    pub channels: u32,
}

#[repr(C, packed)]
struct FloatFormat {
    head: WaveFormat,
    tail: Extensible,
}

fn float_format(channels: u32, rate: u32, mask: u32) -> FloatFormat {
    let block = (channels * 4) as u16;
    FloatFormat {
        head: WaveFormat { tag: TAG_EXTENSIBLE, channels: channels as u16, rate, bytes_per_second: rate * u32::from(block), block, bits: 32, extra: size_of::<Extensible>() as u16 },
        tail: Extensible { valid_bits: 32, mask, sub: subtype(TAG_FLOAT) },
    }
}

/// Interface `iid` of a program's object, or null.
unsafe fn ask(object: *mut c_void, iid: &Guid) -> *mut c_void {
    let mut out = null_mut();
    // SAFETY: a COM object of the program (the caller's contract).
    let status = unsafe { (table::<Unknown>(object).query)(object, iid, &mut out) };
    if status < 0 { null_mut() } else { out }
}

/// Gives back a reference; null is nothing.
///
/// # Safety
/// `object` is null or a COM object whose reference the caller has.
pub unsafe fn release(object: *mut c_void) {
    if !object.is_null() {
        // SAFETY: a reference this module took.
        unsafe { (table::<Unknown>(object).release)(object) };
    }
}

/// What an effect says it can do: its XAPO_FLAG_* bits, once a single
/// buffer in and out is among it.
unsafe fn properties(version: Version, xapo: *mut c_void) -> Result<u32, i32> {
    let mut properties: *mut Registration = null_mut();
    // SAFETY: a living IXAPO (the caller's contract), which allocates its
    // answer as task memory.
    unsafe {
        let status = (table::<XapoTable>(xapo).registration)(xapo, &mut properties);
        if status < 0 || properties.is_null() {
            return Err(E_INVALID_CALL);
        }
        let p = properties.read_unaligned();
        opos_com::free(properties.cast());
        let one = (p.min_inputs..=p.max_inputs).contains(&1) && (p.min_outputs..=p.max_outputs).contains(&1);
        if one || version == Version::V7 { Ok(p.flags) } else { Err(E_INVALID_CALL) }
    }
}

/// Asks an effect for its properties and lets it go again. Whether it can
/// turn `channels.0` into `channels.1` is part of the answer.
unsafe fn look(version: Version, effect: *mut c_void, channels: (u32, u32)) -> Result<u32, i32> {
    // SAFETY: the program's object (the caller's contract).
    unsafe {
        let xapo = ask(effect, iids(version).0);
        if xapo.is_null() {
            return Err(E_INVALID_CALL);
        }
        let flags = properties(version, xapo);
        release(xapo);
        let flags = flags?;
        // One that must work in place has to be able to, too.
        let must = version == Version::V9 && flags & abi::XAPO_INPLACE_REQUIRED != 0;
        let can = flags & abi::XAPO_INPLACE_SUPPORTED != 0 && channels.0 == channels.1;
        if must && !can { Err(E_INVALID_CALL) } else { Ok(flags) }
    }
}

fn iids(version: Version) -> (&'static Guid, &'static Guid) {
    match version {
        Version::V9 => (&abi::IID_XAPO, &abi::IID_XAPO_PARAMETERS),
        Version::V7 => (&abi::IID_XAPO_7, &abi::IID_XAPO_PARAMETERS_7),
    }
}

impl Chain {
    fn empty(channels: u32) -> Chain {
        Chain { effects: Vec::new(), slots: Vec::new(), on: Vec::new(), channels }
    }

    /// Takes a program's chain for a voice of `channels` whose effects run
    /// at `rate`, `frames` at most in a pass.
    ///
    /// # Safety
    /// `chain` is null or a chain of living effect objects.
    pub unsafe fn take(version: Version, chain: *const EffectChain, channels: u32, rate: u32, frames: u32) -> Result<Chain, i32> {
        let mut made = Chain::empty(channels);
        if chain.is_null() {
            return Ok(made);
        }
        // SAFETY: the caller's contract.
        let EffectChain { count, effects } = unsafe { chain.read_unaligned() };
        if count == 0 || effects.is_null() {
            return if version == Version::V7 { Ok(made) } else { Err(E_INVALID_CALL) };
        }
        // SAFETY: as above.
        let given: Vec<_> = (0..count as usize).map(|i| unsafe { effects.add(i).read_unaligned() }).collect();
        for d in &given {
            if d.effect.is_null() || d.channels == 0 {
                return Err(E_INVALID_CALL);
            }
            if d.channels > abi::MAX_CHANNELS {
                return Err(if version == Version::V7 { E_XAPO_CREATION_FAILED } else { E_INVALID_CALL });
            }
        }
        // 2.9 looks at all of them before it takes the first.
        if version == Version::V9 {
            let mut from = channels;
            for d in &given {
                // SAFETY: a living effect object.
                unsafe { look(version, d.effect, (from, d.channels))? };
                from = d.channels;
            }
        }
        let mut mask = speakers(version, channels);
        for d in &given {
            // SAFETY: as above.
            let program = unsafe { Program::take(version, d.effect, (made.channels, d.channels), mask, rate, frames)? };
            mask = program.masks.1;
            made.slots.push(Slot { xapo: program.xapo, parameters: program.parameters });
            made.on.push(d.enabled != 0);
            made.effects.push(Box::new(program));
            made.channels = d.channels;
        }
        Ok(made)
    }
}

impl Program {
    unsafe fn take(version: Version, effect: *mut c_void, channels: (u32, u32), mask: u32, rate: u32, frames: u32) -> Result<Program, i32> {
        let (iid, parameters) = iids(version);
        // SAFETY: the program's object (the caller's contract); what `drop`
        // releases is taken here.
        let mut program = unsafe {
            let flags = look(version, effect, channels)?;
            let xapo = ask(effect, iid);
            if xapo.is_null() {
                return Err(E_INVALID_CALL);
            }
            let in_place = channels.0 == channels.1 && flags & (abi::XAPO_INPLACE_SUPPORTED | abi::XAPO_INPLACE_REQUIRED) != 0;
            // The speakers are known as long as they are the same ones.
            let same = if version == Version::V7 { channels.0 == channels.1 } else { in_place };
            Program { xapo, parameters: ask(effect, parameters), channels, masks: (mask, if same { mask } else { 0 }), in_place, locked: None, input: Vec::new(), output: Vec::new() }
        };
        if version == Version::V7 {
            // SAFETY: the effect's interface, taken above.
            let _ = unsafe { properties(version, program.xapo) };
        }
        program.lock_for(rate, frames)?;
        Ok(program)
    }

    fn table(&self) -> &'static XapoTable {
        // SAFETY: a living IXAPO, whose table outlives it.
        unsafe { table(self.xapo) }
    }

    /// Locks it for passes of `frames` at `rate`. One that refuses is as
    /// locked as one that does not: it is unlocked in the end.
    fn lock_for(&mut self, rate: u32, frames: u32) -> Result<(), i32> {
        self.unlock();
        let from = float_format(self.channels.0, rate, self.masks.0);
        let other = float_format(self.channels.1, rate, self.masks.1);
        let to = if self.channels.0 == self.channels.1 && self.masks.0 == self.masks.1 { &from } else { &other };
        let (input, output) = (LockParameters { format: (&raw const from).cast(), frames }, LockParameters { format: (&raw const *to).cast(), frames });
        self.locked = Some((rate, frames));
        // SAFETY: the program's effect, with formats that live through the call.
        let status = unsafe { (self.table().lock)(self.xapo, 1, &input, 1, &output) };
        if status < 0 {
            return Err(status);
        }
        let room = |channels: u32| (frames * channels).div_ceil(4) as usize;
        self.input.resize(room(self.channels.0), [0.0; 4]);
        self.output.resize(room(self.channels.1), [0.0; 4]);
        Ok(())
    }

    fn unlock(&mut self) {
        if self.locked.take().is_some() {
            // SAFETY: the program's effect, which is locked.
            unsafe { (self.table().unlock)(self.xapo) };
        }
    }
}

impl Drop for Program {
    fn drop(&mut self) {
        self.unlock();
        // SAFETY: the references `take` took.
        unsafe {
            release(self.parameters);
            release(self.xapo);
        }
    }
}

impl Effect for Program {
    fn channels(&self) -> (u32, u32) {
        self.channels
    }

    fn lock(&mut self, rate: u32, frames: u32) {
        if self.locked.is_none_or(|l| l.0 != rate) && self.lock_for(rate, frames).is_err() {
            // An effect that refuses the new rate gives silence from now on.
            self.unlock();
        }
    }

    fn run(&mut self, input: &[f32], sound: bool, out: &mut [f32], on: bool) -> bool {
        let frames = out.len() / self.channels.1 as usize;
        let ready = self.locked.is_some_and(|(_, most)| frames <= most as usize);
        let taken = if self.in_place { self.output.as_flattened_mut() } else { self.input.as_flattened_mut() };
        if !ready || input.len() > taken.len() {
            return false;
        }
        if sound {
            taken[..input.len()].copy_from_slice(input);
        } else {
            taken.fill(0.0);
        }
        let from = ProcessParameters { buffer: taken.as_mut_ptr().cast(), flags: if sound { BUFFER_VALID } else { BUFFER_SILENT }, frames: frames as u32 };
        // In place both are the same buffer; else the output comes in empty.
        let flags = if self.in_place { from.flags } else { BUFFER_SILENT };
        let mut to = ProcessParameters { buffer: self.output.as_mut_ptr().cast(), flags, frames: frames as u32 };
        // SAFETY: a locked effect, and aligned buffers of the size it was locked for.
        unsafe { (self.table().process)(self.xapo, 1, &from, 1, &mut to, on.into()) };
        if to.flags == BUFFER_SILENT {
            return false;
        }
        out.copy_from_slice(&self.output.as_flattened()[..out.len()]);
        true
    }

    fn parameters(&mut self, bytes: &[u8]) {
        if !self.parameters.is_null() {
            // SAFETY: the program's IXAPOParameters and as many bytes as said.
            unsafe { (table::<XapoParametersTable>(self.parameters).set)(self.parameters, bytes.as_ptr().cast(), bytes.len() as u32) };
        }
    }
}
