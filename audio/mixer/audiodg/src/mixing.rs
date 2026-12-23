//! The mixing thread. While something plays it does one pass for each of
//! the device's periods and calls DONE; it allocates nothing, waits for
//! nothing but the device, and writes no log. When nothing has played for
//! ten seconds it gives the device back and sleeps until the second thread
//! wakes it. Every new list is followed by a DONE, for STOP waits until the
//! mixer no longer touches a ring.

use crate::output::Output;
use crate::sys;
use alloc::boxed::Box;
use alloc::vec::Vec;
use core::ffi::c_void;
use opos_audioclient::nt::{self, Handle, INFINITE};
use opos_mixer::{By, Engine, Fault, List, Mailbox, Report};
use opos_winabi::audio::*;
use opos_winabi::plain::Plain;

/// Periods without a sound after which the device stops: ten seconds.
const IDLE_PERIODS: u64 = 10 * (RATE / PERIOD) as u64;
/// Until an output that failed is tried again.
const RETRY_MS: u32 = 1_000;

/// What the two threads share.
pub struct Link {
    pub mailbox: Mailbox,
    /// Set after a list was published: wakes a sleeping mixing thread.
    pub kick: Handle,
    /// `\Device\Audio\Mixer`.
    pub mixer: Handle,
}

/// The mixing thread; `link` is a `&'static Link`.
pub unsafe extern "system" fn thread(link: *mut c_void) -> u32 {
    // SAFETY: `streams::run` passes a leaked Link.
    let link = unsafe { &*link.cast::<Link>() };
    sys::set_priority(sys::MIXING);
    sys::flush_denormals();
    let mut m = Mixing {
        link,
        engine: Engine::new(),
        list: List::new(0, Level { volume: 0.0, muted: 1 }, 0, Vec::new()),
        message: Vec::with_capacity(size_of::<Mixed>() + MAX_STREAMS * size_of::<StreamDone>()),
        passes: 0,
        missed: [0; 2],
    };
    loop {
        link.mailbox.take(&mut m.list);
        let failed = if m.list.running() { m.play().err() } else { None };
        if let Some(e) = failed {
            // A card that fails is rare enough for a line of the log.
            opos_dllrt::log(format_args!("audiodg: output {:#x} failed: {e:#010x}", m.list.output));
        } else if m.list.running() {
            continue; // on another output
        }
        if let Err(e) = m.rest() {
            opos_dllrt::log(format_args!("audiodg: DONE failed: {e:#010x}"));
        }
        link.kick.wait(if failed.is_some() { RETRY_MS } else { INFINITE });
    }
}

struct Mixing {
    link: &'static Link,
    engine: Engine,
    list: Box<List>,
    /// DONE's input, its memory kept.
    message: Vec<u8>,
    passes: u64,
    missed: [u64; 2],
}

impl Mixing {
    /// Plays on the output the list names until nothing plays any more or
    /// another output is chosen.
    fn play(&mut self) -> Result<(), i32> {
        let output = Output::open(self.list.output)?;
        let r = self.play_on(&output);
        self.engine.close();
        drop(output); // which stops it
        self.tell_faults();
        let (passes, [host, own]) = (self.passes, self.missed);
        opos_dllrt::log(format_args!("OPOS-METRIC audio_glitches passes={passes} host={host} own={own}"));
        // The sound tests wait for this line.
        opos_dllrt::log(format_args!("audiodg: stopped after {passes} passes, missed host={host} own={own}"));
        (self.passes, self.missed) = (0, [0; 2]);
        r
    }

    /// What went wrong while the card ran, a line for each. The sound tests
    /// look here for whatever is wrong in a recording.
    fn tell_faults(&self) {
        let (faults, more) = self.engine.faults().all();
        for Fault { by, first, last, count } in faults {
            match by {
                By::Host => opos_dllrt::log(format_args!("audiodg: fault period={first} to={last} count={count} by=host")),
                By::Own => opos_dllrt::log(format_args!("audiodg: fault period={first} to={last} count={count} by=own")),
                By::Stream(id) => opos_dllrt::log(format_args!("audiodg: fault period={first} to={last} stream={id} starved={count}")),
            }
        }
        if more > 0 {
            opos_dllrt::log(format_args!("audiodg: {more} more faults"));
        }
    }

    fn play_on(&mut self, output: &Output) -> Result<(), i32> {
        self.engine.open(output.device().ok_or(nt::status::INVALID_PARAMETER)?);
        // The first periods, before it starts.
        let mut now = output.now()?;
        self.pass(&now)?;
        output.start()?;
        self.engine.started();
        let mut idle = 0;
        while idle < IDLE_PERIODS {
            let before = now.periods;
            now = output.wait(before)?;
            self.link.mailbox.take(&mut self.list);
            if self.list.output != output.asked {
                break;
            }
            idle = if self.pass(&now)? { 0 } else { idle + (now.periods - before) };
        }
        Ok(())
    }

    /// One pass; whether something plays.
    fn pass(&mut self, now: &OutputNow) -> Result<bool, i32> {
        let r = self.engine.pass(&self.list, now, nt::now);
        self.passes += 1;
        self.missed[0] += u64::from(r.mixed.late_host);
        self.missed[1] += u64::from(r.mixed.late_own);
        done(&self.link.mixer, &mut self.message, &r)
    }

    /// Without a device: the list is in use, and nothing is mixed.
    fn rest(&mut self) -> Result<bool, i32> {
        done(&self.link.mixer, &mut self.message, &self.engine.idle(&self.list, nt::now()))
    }
}

/// Tells the kernel what a pass did; whether something plays.
fn done(mixer: &Handle, message: &mut Vec<u8>, r: &Report) -> Result<bool, i32> {
    message.clear();
    message.extend_from_slice(r.mixed.as_bytes());
    r.dones.iter().for_each(|d| message.extend_from_slice(d.as_bytes()));
    nt::control(mixer, DONE, message, &mut [0; 4])?;
    Ok(r.busy)
}
