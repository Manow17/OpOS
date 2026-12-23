//! What the kernel knows about streams, sessions and levels, under one
//! lock (see the module above for its rules).

use super::kept::{self, Unsaved};
use super::mixer::Supervised;
use super::{abi, bump, wake_changed};
use crate::mm::section::DataSection;
use crate::ntstatus::*;
use crate::proc::Process;
use crate::proc::event::Event;
use crate::sync::{SpinLock, SpinLockGuard};
use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;

/// 1.0 and 0.0 as the bits of an `f32`.
const ONE: f32 = 1.0;
pub const FULL: abi::Level = abi::Level { volume: ONE, muted: 0 };

/// A program's stream, from the opening of its handle to its closing.
pub struct Entry {
    pub id: u32,
    /// None until FORMAT.
    pub made: Option<Made>,
    pub event: Option<Arc<Event>>,
    pub running: bool,
    /// While the mixer may still be in a pass that uses the ring: the
    /// serial its list must have for that to be over (the last STOP's).
    pub settling: Option<u32>,
    pub epoch: u32,
    pub volume: [f32; abi::MAX_CHANNELS],
    /// From the mixer's last DONE.
    pub played: u64,
    pub time: u64,
    pub starved: u64,
    pub peak: [f32; 2],
}

/// What FORMAT gave a stream.
pub struct Made {
    pub format: abi::StreamFormat,
    pub section: Arc<DataSection>,
    /// Index-free link to its session.
    pub session: Key,
    /// The mixer's handle of the section, once it was given one (0: not).
    pub given: u64,
}

/// A program's file name, zero-terminated.
pub type Program = [u16; 64];

/// Which session: a GUID within a process.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Key {
    pub id: [u8; 16],
    pub process: u32,
}

pub struct Session {
    pub key: Key,
    pub process: Weak<Process>,
    pub level: abi::Level,
    pub name: [u16; 64],
    pub program: Program,
}

pub struct State {
    /// In the order of their ids.
    pub streams: Vec<Entry>,
    next_id: u32,
    pub sessions: Vec<Session>,
    pub master: abi::Level,
    pub peak: [f32; 2],
    /// SET_OUTPUT's: an id or DEFAULT.
    pub chosen: u32,
    pub mixer: Supervised,
    pub unsaved: Unsaved,
}

static STATE: SpinLock<State> = SpinLock::new(State {
    streams: Vec::new(),
    next_id: 1,
    sessions: Vec::new(),
    master: FULL,
    peak: [0.0; 2],
    chosen: abi::DEFAULT,
    mixer: Supervised::new(),
    unsaved: Unsaved::new(),
});

pub fn lock() -> SpinLockGuard<'static, State> {
    STATE.lock()
}

impl State {
    /// A new stream's id.
    pub fn add(&mut self) -> Result<u32, NtStatus> {
        if self.streams.len() >= abi::MAX_STREAMS || self.streams.try_reserve(1).is_err() {
            return Err(INSUFFICIENT_RESOURCES);
        }
        let id = self.next_id;
        // Ids are never used again; after 2^32 streams there are no more.
        self.next_id = id.checked_add(1).ok_or(INSUFFICIENT_RESOURCES)?;
        self.streams.push(Entry {
            id,
            made: None,
            event: None,
            running: false,
            settling: None,
            epoch: 0,
            volume: [ONE; abi::MAX_CHANNELS],
            played: 0,
            time: 0,
            starved: 0,
            peak: [0.0; 2],
        });
        Ok(id)
    }

    pub fn stream(&mut self, id: u32) -> Option<&mut Entry> {
        let i = self.streams.binary_search_by_key(&id, |s| s.id).ok()?;
        self.streams.get_mut(i)
    }

    /// The stream's entry and what FORMAT gave it; STATUS_INVALID_DEVICE_STATE
    /// before that.
    pub fn made(&mut self, id: u32) -> Result<&mut Entry, NtStatus> {
        self.stream(id).filter(|s| s.made.is_some()).ok_or(INVALID_DEVICE_STATE)
    }

    /// Takes the stream out, to be dropped without the lock.
    pub fn remove(&mut self, id: u32) -> Option<Entry> {
        let i = self.streams.binary_search_by_key(&id, |s| s.id).ok()?;
        Some(self.streams.remove(i))
    }

    /// The streams that have a format, and what it gave them.
    pub fn playable(&self) -> impl Iterator<Item = (&Entry, &Made)> {
        self.streams.iter().filter_map(|s| s.made.as_ref().map(|m| (s, m)))
    }

    pub fn running(&self) -> usize {
        self.streams.iter().filter(|s| s.running).count()
    }

    /// Puts the running streams' events into `to` (with room for
    /// MAX_STREAMS), to be set without the lock.
    pub fn events(&self, to: &mut Vec<Arc<Event>>) {
        to.extend(self.streams.iter().filter(|s| s.running).filter_map(|s| s.event.clone()));
    }

    /// No pass can use a ring any more whose stream stopped before `serial`.
    pub fn settle(&mut self, serial: u32) {
        for s in &mut self.streams {
            if s.settling.is_some_and(|until| serial.wrapping_sub(until) as i32 >= 0) {
                s.settling = None;
            }
        }
    }

    fn has(&self, key: Key) -> bool {
        self.sessions.iter().any(|s| s.key == key)
    }

    fn uses(&self, key: Key) -> bool {
        self.playable().any(|(_, m)| m.session == key)
    }

    /// Makes `p`'s session `key` if there is none, with the level `kept`;
    /// whether it did. When there are too many, the oldest without a stream
    /// goes: a program can name sessions it never plays in.
    fn enter(&mut self, p: &Arc<Process>, key: Key, program: Program, kept: Option<abi::Level>) -> Result<bool, NtStatus> {
        let new = !self.has(key);
        if new {
            if self.sessions.len() >= abi::MAX_SESSIONS {
                let idle = self.sessions.iter().position(|s| !self.uses(s.key)).ok_or(INSUFFICIENT_RESOURCES)?;
                self.sessions.remove(idle);
            }
            self.sessions.try_reserve(1).map_err(|_| INSUFFICIENT_RESOURCES)?;
            let level = self.unsaved.program(&program).or(kept).unwrap_or(FULL);
            self.sessions.push(Session { key, process: Arc::downgrade(p), level, name: [0; 64], program });
        }
        Ok(new)
    }

    pub fn session(&mut self, key: Key) -> Option<&mut Session> {
        self.sessions.iter_mut().find(|s| s.key == key)
    }

    pub fn level_of(&self, key: Key) -> abi::Level {
        self.sessions.iter().find(|s| s.key == key).map_or(FULL, |s| s.level)
    }
}

/// Runs `f` on the state in which `p` has the session `id`, which is made if
/// there is none; `f` is told whether it was.
pub fn enter<R>(p: &Arc<Process>, id: [u8; 16], f: impl FnOnce(&mut State, Key, bool) -> R) -> Result<R, NtStatus> {
    let mut program = [0; 64];
    for (to, c) in program[..63].iter_mut().zip(p.name.encode_utf16()) {
        *to = c;
    }
    let key = Key { id, process: p.pid as u32 };
    prune();
    loop {
        let written = lock().unsaved.written;
        let kept = kept::program(&program);
        let mut st = lock();
        // What was read may be older than what was just written.
        if st.unsaved.written == written {
            let new = st.enter(p, key, program, kept)?;
            return Ok(f(&mut st, key, new));
        }
    }
}

/// Forgets the sessions of processes that have ended (or are ending and
/// have closed their last stream).
pub fn prune() {
    let unused: Vec<(Key, Weak<Process>)> = {
        let st = lock();
        st.sessions.iter().filter(|s| !st.uses(s.key)).map(|s| (s.key, s.process.clone())).collect()
    };
    let mut forgot = false;
    // Looked at without the lock: the process may go with this reference.
    for (key, process) in unused {
        if process.upgrade().is_none_or(|p| p.is_terminating()) {
            let mut st = lock();
            if !st.uses(key) {
                st.sessions.retain(|s| s.key != key);
                bump();
                forgot = true;
            }
        }
    }
    if forgot {
        wake_changed();
    }
}

/// Whether two levels are the same, bit for bit.
pub fn same(a: &abi::Level, b: &abi::Level) -> bool {
    a.volume.to_bits() == b.volume.to_bits() && a.muted == b.muted
}

/// The louder of two peaks. The kernel does no floating point: positive
/// numbers are in the order of their bits, and anything else counts as 0.
pub fn louder(a: f32, b: f32) -> f32 {
    let bits = |v: f32| if v.to_bits() <= f32::INFINITY.to_bits() { v.to_bits() } else { 0 };
    f32::from_bits(bits(a).max(bits(b)))
}
