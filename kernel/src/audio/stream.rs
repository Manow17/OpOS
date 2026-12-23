//! `\Device\Audio\Stream`: a program's stream (interface B). Opening the
//! device makes one; FORMAT makes its ring, a section the program writes
//! and the mixer reads (the other way round for loopback); closing the
//! handle, or the process's end, ends it.
//!
//! STOP and RESET give the ring back to the program: they return once the
//! mixer has finished a pass with a list of streams (STREAMS) made after
//! the stop, so no later pass touches the ring. The mixer names the list a
//! pass used by its serial. A mixer that hangs holds nobody up for long
//! ([`SETTLE_MS`]).

use super::state::{self, Made};
use super::{abi, bump, fits, get, give, mixer, nothing, put, take_back, wait, wake_changed};
use crate::mm::PAGE_SIZE;
use crate::mm::aspace::prot;
use crate::mm::section::DataSection;
use crate::ntstatus::*;
use crate::proc::Process;
use crate::proc::handle::Object;
use crate::sched::{Mutex, WaitQueue};
use alloc::sync::Arc;

/// Longest STOP and RESET wait for the mixer.
const SETTLE_MS: u32 = 100;

/// Every speaker a mask can name.
const SPEAKERS: u32 = (1 << 18) - 1;
const FRONT: u32 = 3;

/// STOP and RESET wait here for the mixer's DONE (or its end).
pub static SETTLED: WaitQueue = WaitQueue::new();

/// A handle to a stream.
pub struct Stream {
    id: u32,
    /// One FORMAT at a time.
    making: Mutex<()>,
}

impl Stream {
    pub fn new() -> Result<Stream, NtStatus> {
        Ok(Stream { id: state::lock().add()?, making: Mutex::new(()) })
    }

    pub fn ioctl(&self, p: &Arc<Process>, code: u32, data: &[u8], reply: &mut [u8]) -> Result<usize, NtStatus> {
        match code {
            abi::FORMAT => {
                fits::<abi::StreamOpened>(reply)?;
                put(reply, &self.format(p, get(data)?)?)
            }
            abi::START | abi::STOP | abi::RESET => {
                nothing(data)?;
                nothing(reply)?;
                match code {
                    abi::START => self.start()?,
                    abi::STOP => self.stop()?,
                    _ => self.reset()?,
                }
                Ok(0)
            }
            abi::EVENT => {
                nothing(reply)?;
                let event = match get::<u64>(data)? {
                    0 => None,
                    h => match p.handles.lock().get(h).ok_or(INVALID_HANDLE)? {
                        Object::Event(e) => Some(e),
                        _ => return Err(OBJECT_TYPE_MISMATCH),
                    },
                };
                let old = core::mem::replace(&mut state::lock().made(self.id)?.event, event);
                drop(old);
                Ok(0)
            }
            abi::VOLUME => {
                nothing(reply)?;
                let volume: [f32; abi::MAX_CHANNELS] = get(data)?;
                {
                    let mut st = state::lock();
                    let s = st.made(self.id)?;
                    if s.volume.map(f32::to_bits) == volume.map(f32::to_bits) {
                        return Ok(0);
                    }
                    s.volume = volume;
                    bump();
                }
                wake_changed();
                Ok(0)
            }
            abi::INFO => {
                nothing(data)?;
                fits::<abi::StreamInfo>(reply)?;
                let info = {
                    let mut st = state::lock();
                    let lost = st.mixer.lost();
                    let s = st.made(self.id)?;
                    let state = match (s.running, lost) {
                        (false, _) => abi::STOPPED,
                        (true, false) => abi::RUNNING,
                        (true, true) => abi::LOST,
                    };
                    abi::StreamInfo { played: s.played, time: s.time, starved: s.starved, state, reserved: 0 }
                };
                put(reply, &info)
            }
            _ => Err(INVALID_DEVICE_REQUEST),
        }
    }

    fn format(&self, p: &Arc<Process>, f: abi::StreamFormat) -> Result<abi::StreamOpened, NtStatus> {
        let frame = frame_of(&f).ok_or(INVALID_PARAMETER)?;
        let _one = self.making.lock();
        if state::lock().made(self.id).is_ok() {
            return Err(INVALID_DEVICE_STATE);
        }
        let bytes = (abi::RING_DATA as u64 + u64::from(f.ring) * u64::from(frame)).next_multiple_of(PAGE_SIZE);
        let section = DataSection::memory(bytes, prot::READWRITE, false)?;
        let handle = give(p, section.clone())?;
        let made = state::enter(p, f.session, |st, session, _| {
            if let Some(s) = st.stream(self.id) {
                s.made = Some(Made { format: f, section, session, given: 0 });
            }
            bump();
        });
        if let Err(e) = made {
            take_back(p, handle);
            return Err(e);
        }
        wake_changed();
        Ok(abi::StreamOpened { section: handle, bytes: bytes as u32, frame, id: self.id, reserved: 0 })
    }

    fn start(&self) -> Result<(), NtStatus> {
        state::lock().made(self.id)?;
        // The first one starts the mixer.
        mixer::ensure()?;
        {
            let mut st = state::lock();
            let s = st.made(self.id)?;
            if s.running {
                return Ok(());
            }
            s.running = true;
            // A mixer that ended since `ensure` starts again for this one.
            st.mixer.want();
            bump();
        }
        mixer::wake();
        wake_changed();
        Ok(())
    }

    fn stop(&self) -> Result<(), NtStatus> {
        {
            let mut st = state::lock();
            let mixed = st.mixer.attached();
            let s = st.made(self.id)?;
            if s.running {
                s.running = false;
                s.peak = [0.0; 2];
                s.settling = Some(bump()).filter(|_| mixed);
            }
        }
        wake_changed();
        self.settle()
    }

    fn reset(&self) -> Result<(), NtStatus> {
        {
            let mut st = state::lock();
            let s = st.made(self.id)?;
            if s.running {
                return Err(INVALID_DEVICE_STATE);
            }
            s.epoch = s.epoch.wrapping_add(1);
            (s.played, s.time, s.starved) = (0, 0, 0);
            bump();
        }
        wake_changed();
        self.settle()
    }

    /// Waits until no pass of the mixer can touch the ring any more.
    fn settle(&self) -> Result<(), NtStatus> {
        wait(&SETTLED, SETTLE_MS, || state::lock().stream(self.id).is_none_or(|s| s.settling.is_none()))
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        let gone = {
            let mut st = state::lock();
            let gone = st.remove(self.id);
            bump();
            gone
        };
        // Its ring's memory, unless somebody still maps it.
        drop(gone);
        state::prune();
        wake_changed();
    }
}

/// The bytes of a frame of `f`; None if `f` is not a format.
fn frame_of(f: &abi::StreamFormat) -> Option<u32> {
    let sample = match f.sample {
        abi::SAMPLE_U8 => 1,
        abi::SAMPLE_I16 => 2,
        abi::SAMPLE_I24 => 3,
        abi::SAMPLE_I32 | abi::SAMPLE_F32 => 4,
        _ => return None,
    };
    let fine = (1_000..=200_000).contains(&f.rate)
        && (1..=abi::MAX_CHANNELS as u32).contains(&f.channels)
        && f.mask & !SPEAKERS == 0
        && (f.mask == 0 || f.mask.count_ones() == f.channels)
        && f.flags & !abi::LOOPBACK == 0;
    // Loopback is the mix as it is.
    let mix = f.rate == abi::RATE && f.channels == 2 && f.sample == abi::SAMPLE_F32 && matches!(f.mask, 0 | FRONT);
    if !fine || (f.flags & abi::LOOPBACK != 0 && !mix) {
        return None;
    }
    let frame = sample * f.channels;
    (f.ring > 0 && u64::from(f.ring) * u64::from(frame) <= u64::from(abi::MAX_RING_BYTES)).then_some(frame)
}
