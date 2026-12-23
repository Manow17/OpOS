//! `\Device\Audio\Render`: the mixer's way to a sound card (interface A).
//! OPEN makes the cyclic buffer, memory the mixer and the card share, and
//! the card repeats it until the handle closes; WAIT follows its periods.

use super::{Buffer, CARDS, Cancel, Played, Slot, abi, answer_outputs, every_output, fits, get, give, mixer, nothing, put, serial, take_back};
use crate::mm::section::DataSection;
use crate::ntstatus::*;
use crate::proc::Process;
use crate::sched::Mutex;
use crate::sync::SpinLock;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::Ordering;

/// Largest cyclic buffer: 256 pages, as many as an HD Audio stream's list
/// has entries.
const MAX_BYTES: u64 = 1 << 20;

/// The process that has the device open, and what its handles play.
struct Owner {
    pid: u64,
    handles: Vec<Arc<Opened>>,
}

static OWNER: SpinLock<Option<Owner>> = SpinLock::new(None);

/// What a handle plays; None before OPEN.
type Opened = Mutex<Option<Playing>>;

/// A handle to the device.
pub struct Render {
    pid: u64,
    playing: Arc<Opened>,
    waits: Cancel,
}

/// An opened output.
struct Playing {
    slot: &'static Slot,
    /// The card has the buffer's frames until `close`.
    _buffer: Arc<DataSection>,
    _claim: Claim,
}

impl Render {
    pub fn new(p: &Arc<Process>) -> Result<Render, NtStatus> {
        mixer::may_play(p)?;
        let playing = Arc::new(Opened::new(None));
        let mut owner = OWNER.lock();
        let owner = owner.get_or_insert_with(|| Owner { pid: p.pid, handles: Vec::new() });
        if owner.pid != p.pid {
            return Err(SHARING_VIOLATION);
        }
        owner.handles.push(playing.clone());
        Ok(Render { pid: p.pid, playing, waits: Cancel::default() })
    }

    pub fn ioctl(&self, p: &Arc<Process>, code: u32, data: &[u8], reply: &mut [u8]) -> Result<usize, NtStatus> {
        // For the process that opened it, whoever else was given the handle.
        if p.pid != self.pid {
            return Err(ACCESS_DENIED);
        }
        match code {
            abi::OUTPUTS => answer_outputs(every_output, data, reply),
            abi::OPEN => {
                fits::<abi::OpenedOutput>(reply)?;
                put(reply, &self.open(p, get(data)?)?)
            }
            abi::START | abi::STOP => {
                nothing(data)?;
                nothing(reply)?;
                let playing = self.playing.lock();
                let on = playing.as_ref().ok_or(INVALID_DEVICE_STATE)?;
                if code == abi::START { on.start()? } else { on.stop() }
                Ok(0)
            }
            abi::WAIT => {
                fits::<abi::OutputNow>(reply)?;
                put(reply, &self.wait(get(data)?)?)
            }
            abi::CANCEL => {
                nothing(data)?;
                nothing(reply)?;
                // First, so that a WAIT after an OPEN that comes now sees it.
                self.waits.cancel();
                if let Some(on) = &*self.playing.lock() {
                    on.slot.waiters.wake_all();
                }
                Ok(0)
            }
            abi::AMPLIFIER => {
                fits::<i32>(reply)?;
                let value = get(data)?;
                let playing = self.playing.lock();
                put(reply, &playing.as_ref().ok_or(INVALID_DEVICE_STATE)?.slot.card.amplifier(value))
            }
            _ => Err(INVALID_DEVICE_REQUEST),
        }
    }

    fn open(&self, p: &Arc<Process>, how: abi::OpenOutput) -> Result<abi::OpenedOutput, NtStatus> {
        let output = every_output().into_iter().find(|o| o.id == how.output).ok_or(INVALID_PARAMETER)?;
        let rate = abi::RATES.iter().position(|&r| r == how.rate).ok_or(INVALID_PARAMETER)?;
        // Stereo, of 16 or 32-bit samples.
        let frame = if how.bits == abi::BITS_16 { 4 } else { 8 };
        let bytes = u64::from(how.period) * u64::from(how.periods) * frame;
        let fine = how.reserved == 0
            && output.rates & 1 << rate != 0
            && how.bits.is_power_of_two()
            && output.bits & how.bits != 0
            && (2..=16).contains(&how.periods)
            && how.period > 0
            && u64::from(how.period) * frame % 128 == 0
            && bytes <= MAX_BYTES;
        if !fine {
            return Err(INVALID_PARAMETER);
        }
        let mut playing = self.playing.lock();
        if playing.is_some() {
            return Err(INVALID_DEVICE_STATE);
        }
        let slot = *CARDS.lock().get((how.output >> 8) as usize).ok_or(INVALID_PARAMETER)?;
        let claim = Claim::new(slot)?;
        let limit = if slot.card.low_memory() { 1 << 32 } else { u64::MAX };
        let (buffer, frames) = DataSection::resident(bytes, limit)?;
        let section = give(p, buffer.clone())?;
        let opened = slot.card.open(&abi::OpenOutput { output: how.output & 0xFF, ..how }, &frames);
        if let Err(e) = opened {
            take_back(p, section);
            return Err(e);
        }
        let length = u64::from(how.period);
        let buffer_of_card = Buffer { frames, period: (length * frame) as usize, length, periods: u64::from(how.periods) };
        *slot.clock.lock() = Played::new(Some(buffer_of_card));
        *playing = Some(Playing { slot, _buffer: buffer, _claim: claim });
        Ok(abi::OpenedOutput { section, bytes: bytes as u32, frame: frame as u32 })
    }

    fn wait(&self, how: abi::WaitOutput) -> Result<abi::OutputNow, NtStatus> {
        // Not holding the handle's lock while it waits: STOP may come.
        let slot = self.playing.lock().as_ref().ok_or(INVALID_DEVICE_STATE)?.slot;
        self.waits.wait(&slot.waiters, how.timeout, || slot.clock.lock().periods > how.periods || serial() != how.serial)?;
        let (periods, period_time, late) = {
            let mut c = slot.clock.lock();
            (c.known, c.silenced) = (c.periods, c.periods);
            (c.periods, c.time, c.late as u32)
        };
        let (position, time) = slot.card.position();
        Ok(abi::OutputNow { periods, period_time, position, time, serial: serial(), late })
    }
}

impl Drop for Render {
    fn drop(&mut self) {
        close(&self.playing);
        let mut owner = OWNER.lock();
        if let Some(o) = owner.as_mut().filter(|o| o.pid == self.pid) {
            o.handles.retain(|h| !Arc::ptr_eq(h, &self.playing));
            if o.handles.is_empty() {
                *owner = None;
            }
        }
    }
}

/// The process `pid` has ended: its outputs are closed even if another
/// process was given a handle of it.
pub fn evict(pid: u64) {
    let gone = {
        let mut owner = OWNER.lock();
        if owner.as_ref().is_some_and(|o| o.pid == pid) { owner.take() } else { None }
    };
    for h in gone.iter().flat_map(|o| &o.handles) {
        close(h);
    }
}

fn close(handle: &Opened) {
    let playing = handle.lock().take();
    drop(playing);
}

impl Playing {
    fn start(&self) -> Result<(), NtStatus> {
        if core::mem::replace(&mut self.slot.clock.lock().playing, true) {
            return Ok(());
        }
        let started = self.slot.card.start();
        if started.is_err() {
            self.slot.clock.lock().playing = false;
        }
        started
    }

    fn stop(&self) {
        if self.slot.clock.lock().playing {
            self.slot.card.stop();
            self.slot.clock.lock().playing = false;
        }
    }
}

impl Drop for Playing {
    fn drop(&mut self) {
        self.stop();
        self.slot.card.close();
        let played = core::mem::replace(&mut *self.slot.clock.lock(), Played::new(None));
        drop(played);
    }
}

/// The right to use a card, given back when dropped.
struct Claim(&'static Slot);

impl Claim {
    fn new(slot: &'static Slot) -> Result<Claim, NtStatus> {
        if slot.busy.swap(true, Ordering::AcqRel) { Err(SHARING_VIOLATION) } else { Ok(Claim(slot)) }
    }
}

impl Drop for Claim {
    fn drop(&mut self) {
        self.0.busy.store(false, Ordering::Release);
    }
}
