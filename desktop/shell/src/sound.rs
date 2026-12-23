//! The system's sound as the desktop shows it: the master volume, the
//! outputs, and a volume for each program that plays (the kernel's
//! `\Device\Audio\Control`, through `opos-audioclient`).
//!
//! Volumes here are whole percents of a slider (`opos_applib::volume`).
//! Settings' Sound page includes this file too (`#[path]`).

use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use opos_applib::volume;
use opos_audioclient::{Control, factor, slider};
use opos_winabi::audio::{DEFAULT, Level, MAX_SESSIONS, Session};

/// A slider's place and whether it is muted.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Volume {
    pub percent: u32,
    pub muted: bool,
}

impl Volume {
    /// The volume after a volume key. Turning it up unmutes, as on
    /// Windows; turning it down leaves it muted.
    pub fn stepped(self, up: bool) -> Volume {
        Volume { percent: volume::step(self.percent, up), muted: self.muted && !up }
    }

    /// The volume a slider dragged to `percent` gives.
    pub fn dragged(percent: u32) -> Volume {
        Volume { percent, muted: false }
    }

    pub fn toggled(self) -> Volume {
        Volume { muted: !self.muted, ..self }
    }
}

/// Where sound can go.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Output {
    pub id: u32,
    pub name: String,
    pub plugged: bool,
    /// `RATES` and `BITS_*` it can do.
    pub rates: u32,
    pub bits: u32,
}

/// A program that plays.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Playing {
    pub id: [u8; 16],
    pub process: u32,
    /// What the program calls its sound, if it does.
    pub name: String,
    /// Its file's name.
    pub program: String,
    pub volume: Volume,
    /// The louder channel of the last period, in percent of its slider.
    pub peak: u32,
}

/// Everything at one moment.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Mix {
    pub master: Volume,
    /// The master's peak, in percent of its slider.
    pub peak: u32,
    /// The output chosen (`DEFAULT`: OpOS picks) and the one that plays.
    pub chosen: u32,
    pub output: u32,
    pub outputs: Vec<Output>,
    pub playing: Vec<Playing>,
}

impl Mix {
    /// The outputs to offer: those plugged in, and the chosen one.
    pub fn offered(&self) -> impl Iterator<Item = &Output> {
        self.outputs.iter().filter(|o| o.plugged || o.id == self.chosen)
    }

    /// The output that plays.
    pub fn current(&self) -> Option<&Output> {
        self.outputs.iter().find(|o| o.id == self.output)
    }
}

/// The connection to the system's sound. `None` for the mix: the system
/// has no sound (yet).
pub struct Sound {
    control: Option<Control>,
    pub mix: Option<Mix>,
}

impl Sound {
    pub fn new() -> Sound {
        let mut s = Sound { control: None, mix: None };
        s.refresh();
        s
    }

    /// Reads everything again; whether anything changed.
    pub fn refresh(&mut self) -> bool {
        if self.control.is_none() {
            self.control = Control::open().ok();
        }
        let new = self.control.as_ref().and_then(read);
        let changed = new != self.mix;
        self.mix = new;
        changed
    }

    pub fn set_master(&mut self, v: Volume) {
        let (Some(c), Some(m)) = (&self.control, &mut self.mix) else { return };
        if m.master != v && c.set_master(Level { volume: factor(volume::place(v.percent)), muted: v.muted.into() }).is_ok() {
            m.master = v;
        }
    }

    /// Sets the volume of the `i`th program that plays.
    pub fn set_playing(&mut self, i: usize, v: Volume) {
        let (Some(c), Some(m)) = (&self.control, &mut self.mix) else { return };
        let Some(p) = m.playing.get_mut(i) else { return };
        if p.volume != v && c.set_session(p.id, p.process, Level { volume: volume::place(v.percent), muted: v.muted.into() }).is_ok() {
            p.volume = v;
        }
    }

    /// Plays on output `id` (`DEFAULT`: OpOS picks).
    pub fn set_output(&mut self, id: u32) {
        if self.control.as_ref().is_some_and(|c| c.set_output(id).is_ok()) {
            self.refresh();
        }
    }
}

fn read(c: &Control) -> Option<Mix> {
    let outputs = c.outputs().ok()?;
    // SAFETY: a Session is integers and floats, for which zeros are fine.
    let mut sessions: Vec<Session> = vec![unsafe { core::mem::zeroed() }; MAX_SESSIONS];
    let levels = c.levels(&mut sessions).ok()?;
    let peak = |p: [f32; 2]| volume::percent(slider(p[0].max(p[1])));
    Some(Mix {
        master: Volume { percent: volume::percent(slider(levels.master.volume)), muted: levels.master.muted != 0 },
        peak: peak(levels.peak),
        chosen: levels.chosen,
        output: levels.output,
        outputs: outputs
            .outputs
            .iter()
            .take(outputs.count as usize)
            .map(|o| Output { id: o.id, name: volume::field_text(&o.name), plugged: o.plugged != 0, rates: o.rates, bits: o.bits })
            .collect(),
        playing: sessions
            .iter()
            .take(levels.count as usize)
            .map(|s| Playing {
                id: s.id,
                process: s.process,
                name: volume::field_text(&s.name),
                program: volume::field_text(&s.program),
                volume: Volume { percent: volume::percent(s.level.volume), muted: s.level.muted != 0 },
                peak: peak(s.peak),
            })
            .collect(),
    })
}

/// Whether `id` lets OpOS pick the output.
pub fn automatic(id: u32) -> bool {
    id == DEFAULT
}

// -------------------------------------------------------- the watcher ----

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CreateThread(sa: usize, stack: usize, start: unsafe extern "system" fn(usize) -> u32, param: usize, flags: u32, tid: usize) -> usize;
    fn CloseHandle(h: usize) -> i32;
    fn Sleep(ms: u32);
}

#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "system" {
    fn PostMessageW(h: usize, m: u32, wp: usize, lp: isize) -> i32;
}

/// The window the watcher tells, and the message it posts.
static WINDOW: AtomicUsize = AtomicUsize::new(0);
static MESSAGE: AtomicU32 = AtomicU32::new(0);
/// A message is on its way: no second one until [`seen`].
static TOLD: AtomicBool = AtomicBool::new(false);

/// Posts `message` to `window` whenever volumes, outputs or the programs
/// that play change (one message at a time: the window calls [`seen`]
/// before it looks). A thread of its own waits for the changes.
pub fn watch(window: usize, message: u32) {
    MESSAGE.store(message, Ordering::Relaxed);
    if WINDOW.swap(window, Ordering::Release) != 0 {
        return;
    }
    // SAFETY: a thread that uses only the statics above; its handle is
    // not needed.
    unsafe {
        let h = CreateThread(0, 0, watcher, 0, 0, 0);
        if h != 0 {
            CloseHandle(h);
        }
    }
}

/// The window looks at the sound now: later changes are told again.
pub fn seen() {
    TOLD.store(false, Ordering::Release);
}

unsafe extern "system" fn watcher(_: usize) -> u32 {
    let mut control = None;
    let mut last = 0;
    loop {
        if control.is_none() {
            control = Control::open().ok();
        }
        // (A wait that ran out of time gives the same serial or an error,
        // as does a system without sound: neither is a change.)
        match control.as_ref().map(|c| c.wait(last, 10_000)) {
            Some(Ok(serial)) if serial != last => {
                last = serial;
                if !TOLD.swap(true, Ordering::AcqRel) {
                    // SAFETY: a plain call.
                    unsafe { PostMessageW(WINDOW.load(Ordering::Acquire), MESSAGE.load(Ordering::Relaxed), 0, 0) };
                }
            }
            Some(Ok(_)) => {}
            // SAFETY: a plain call.
            _ => unsafe { Sleep(1000) },
        }
    }
}
