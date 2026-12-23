//! Volumes that outlast the system: `HKLM\Software\OpOS\Audio` has the
//! master volume and the chosen output, by its name, as ids do not last;
//! `HKCU\Software\OpOS\Audio\Programs\<file name>` has what a program's
//! sessions were last set to. `Volume` is the factor's 32 bits as they are
//! (the kernel does no floating point), `Muted` is 0 or 1.
//!
//! They are read when an audio device is first opened and when a session is
//! made, and written by a thread of their own a second after the last
//! change, so that a slider being dragged writes once; [`save`] does not wait,
//! for the system's end.

use super::state::{self, Program};
use super::{abi, bump, outputs, wake_changed};
use crate::arch::cpu;
use crate::net::config::create_path;
use crate::registry::{self, KeyObject, Pick};
use crate::sched::{self, Mutex, WaitQueue};
use crate::time;
use alloc::string::String;
use alloc::vec::Vec;

const SYSTEM: &str = "\\Registry\\Machine\\SOFTWARE\\OpOS\\Audio";
const PROGRAMS: &str = "\\Registry\\User\\.DEFAULT\\Software\\OpOS\\Audio\\Programs";
const REG_SZ: u32 = 1;
const REG_DWORD: u32 = 4;

/// How long nothing may change before what did is written.
const REST_US: u64 = 1_000_000;

/// What has changed since it was last written (part of the state).
pub struct Unsaved {
    pub master: bool,
    pub output: bool,
    /// Programs' levels: the newest, before the registry has them.
    programs: Vec<(Program, abi::Level)>,
    /// How often programs' levels went to the registry.
    pub written: u64,
    /// When the last change was made (TSC).
    since: u64,
}

impl Unsaved {
    pub const fn new() -> Self {
        Self { master: false, output: false, programs: Vec::new(), written: 0, since: 0 }
    }

    fn any(&self) -> bool {
        self.master || self.output || !self.programs.is_empty()
    }

    /// A change was made; [`wake`] must follow, without the state's lock.
    pub fn touch(&mut self) {
        self.since = cpu::rdtsc();
    }

    pub fn program(&self, name: &Program) -> Option<abi::Level> {
        self.programs.iter().find(|p| p.0 == *name).map(|p| p.1)
    }

    pub fn set_program(&mut self, name: &Program, level: abi::Level) {
        if let Some(p) = self.programs.iter_mut().find(|p| p.0 == *name) {
            p.1 = level;
        } else if self.programs.try_reserve(1).is_ok() {
            // Without memory it is only not kept.
            self.programs.push((*name, level));
        }
    }
}

static WORK: WaitQueue = WaitQueue::new();
/// Whether the volumes were read since the system started.
static READ: Mutex<bool> = Mutex::new(false);
/// Held while changes go to the registry.
static WRITING: Mutex<()> = Mutex::new(());

/// Starts the thread that writes.
pub fn init() {
    sched::spawn("audio-volumes", write_changes);
}

/// Something may have to be written.
pub fn wake() {
    WORK.wake_all();
}

/// The first use of audio reads the master volume and the output.
pub fn first_use() {
    let mut read = READ.lock();
    if !*read {
        self::read();
        *read = true;
    }
}

/// Reads the master volume and the output (again: for the self-tests).
pub fn read() {
    let Some(key) = open(SYSTEM) else { return };
    let master = level(&key);
    let name = registry::with_value(&key, Pick::Name(&wide("Output")), |v| (v.kind == REG_SZ).then(|| v.data.clone())).ok().flatten();
    let output = name.and_then(|n| outputs().iter().find(|o| text(&o.name) == n).map(|o| o.id));
    {
        let mut st = state::lock();
        if let Some(l) = master.filter(|_| !st.unsaved.master) {
            st.master = l;
        }
        if let Some(id) = output.filter(|_| !st.unsaved.output) {
            st.chosen = id;
        }
        bump();
    }
    wake_changed();
}

/// The level the program's sessions were last set to.
pub fn program(name: &Program) -> Option<abi::Level> {
    level(&open(&key_of(name))?)
}

fn write_changes() {
    loop {
        WORK.wait_until(|| state::lock().unsaved.any());
        loop {
            let rested = state::lock().unsaved.since.saturating_add(time::us_to_ticks(REST_US));
            let left = rested.saturating_sub(cpu::rdtsc());
            if left == 0 {
                break;
            }
            sched::sleep_us(time::ticks_to_us(left) + 1);
        }
        write();
    }
}

/// Writes what has changed at once, and waits for what is being written.
pub fn save() {
    write();
}

fn write() {
    let _one = WRITING.lock();
    let (master, output, programs) = {
        let mut st = state::lock();
        let u = &mut st.unsaved;
        let (m, o) = (core::mem::take(&mut u.master), core::mem::take(&mut u.output));
        let programs = u.programs.clone();
        (m.then_some(st.master), o.then_some(st.chosen), programs)
    };
    // What cannot be written is lost: nobody waits for it.
    if let Some(key) = (master.is_some() || output.is_some()).then(|| create_path(SYSTEM)).flatten() {
        if let Some(l) = master {
            set_level(&key, l);
        }
        match output.map(|id| outputs().into_iter().find(|o| o.id == id)) {
            Some(Some(o)) => drop(registry::set_value(&key, &wide("Output"), REG_SZ, &text(&o.name))),
            Some(None) => drop(registry::delete_value(&key, &wide("Output"))),
            None => {}
        }
    }
    for (name, l) in &programs {
        if let Some(key) = create_path(&key_of(name)) {
            set_level(&key, *l);
        }
    }
    // From now on the registry answers for them, unless they moved again.
    let mut st = state::lock();
    st.unsaved.written += 1;
    st.unsaved.programs.retain(|p| !programs.iter().any(|w| w.0 == p.0 && state::same(&w.1, &p.1)));
}

fn open(path: &str) -> Option<KeyObject> {
    registry::open(None, &wide(path), None, registry::KEY_ALL_ACCESS).ok().map(|k| k.0)
}

fn key_of(program: &Program) -> String {
    let len = program.iter().position(|&c| c == 0).unwrap_or(program.len());
    alloc::format!("{PROGRAMS}\\{}", String::from_utf16_lossy(&program[..len]))
}

/// A key's level, if it is one: a program may have written anything there.
fn level(key: &KeyObject) -> Option<abi::Level> {
    let dword = |name: &str| registry::with_value(key, Pick::Name(&wide(name)), |v| <[u8; 4]>::try_from(&v.data[..]).ok().filter(|_| v.kind == REG_DWORD)).ok().flatten().map(u32::from_le_bytes);
    let (volume, muted) = (dword("Volume")?, dword("Muted")?);
    // Positive numbers are in the order of their bits.
    (volume <= 1.0f32.to_bits() && muted <= 1).then(|| abi::Level { volume: f32::from_bits(volume), muted })
}

fn set_level(key: &KeyObject, l: abi::Level) {
    for (name, v) in [("Volume", l.volume.to_bits()), ("Muted", l.muted)] {
        let _ = registry::set_value(key, &wide(name), REG_DWORD, &v.to_le_bytes());
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

/// A name's bytes as REG_SZ has them, with its end.
fn text(name: &[u16; 64]) -> Vec<u8> {
    let len = name.iter().position(|&c| c == 0).unwrap_or(name.len());
    name[..len].iter().chain(&[0]).flat_map(|c| c.to_le_bytes()).collect()
}
