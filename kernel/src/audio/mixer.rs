//! `\Device\Audio\Mixer`: the mixer's side of interface B, and the thread
//! that starts the mixer (`audiodg.exe`) and starts it again.
//!
//! The first START of a stream starts the mixer and waits until it has
//! opened the device. When it goes while streams run, it is started again;
//! they stay RUNNING, silent for that long. One that does not open the
//! device in time, or [`QUICK_DEATHS`] times goes soon after it did, is
//! given up: running streams are LOST, their events are set once so that
//! their programs look, and START fails. The next START tries again.
//!
//! Only the process started here may be the mixer. On a machine booted with
//! `opos.fakes` any process may while none is started. The device is the
//! process's: a handle given to another one is of no use there, and holds
//! nothing up when the mixer has ended.

use super::state::{self, State};
use super::stream::SETTLED;
use super::{abi, fits, get, give, nothing, outputs, put, put_list, render, resolve, serial, take_back, wait, wake_changed};
use crate::arch::cpu;
use crate::ntstatus::*;
use crate::proc::dispatcher::{self, Waitable};
use crate::proc::event::Event;
use crate::proc::{self, Process};
use crate::sched::{self, Mutex, WaitQueue};
use crate::sync::SpinLock;
use crate::{fwcfg, time};
use alloc::sync::Arc;
use alloc::vec::Vec;

/// A mixer that lives shorter than this died soon.
const QUICK_US: u64 = 2_000_000;
const QUICK_DEATHS: u32 = 3;
/// How long one that closed the device may take to end by itself (or to
/// open it again).
const GRACE_MS: u64 = 1_000;

/// The mixer; the self-tests put another program in its place.
const AUDIODG: &str = "audiodg.exe";

/// What is started as the mixer.
#[derive(Clone, Copy)]
pub struct Program {
    pub name: &'static str,
    pub args: &'static str,
    /// How long it may take to open the device.
    pub limit_ms: u32,
}

static PROGRAM: SpinLock<Program> = SpinLock::new(Program { name: AUDIODG, args: "", limit_ms: 2_000 });

/// The supervisor waits here for something to do.
static WORK: WaitQueue = WaitQueue::new();
/// START, and a mixer that opens the device, wait here.
static READY: WaitQueue = WaitQueue::new();

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// A mixer is there, or none is needed.
    Quiet,
    /// One is to be started, or being started.
    Starting,
    /// Given up.
    Lost,
}

/// The mixer as the kernel sees it (part of [`State`]).
pub struct Supervised {
    phase: Phase,
    /// The process that has the device open, and since when (TSC).
    attached: Option<(u64, u64)>,
    child: Option<Child>,
    /// Times a start was given up.
    failures: u32,
    quick_deaths: u32,
}

/// A process started as the mixer.
struct Child {
    process: Arc<Process>,
    /// Set when it opens the device and when it closes it.
    moved: Arc<Event>,
}

impl Supervised {
    pub const fn new() -> Self {
        Self { phase: Phase::Quiet, attached: None, child: None, failures: 0, quick_deaths: 0 }
    }

    pub fn attached(&self) -> bool {
        self.attached.is_some()
    }

    fn attached_by(&self, pid: u64) -> bool {
        self.attached.is_some_and(|(p, _)| p == pid)
    }

    /// The process `pid` came or went; what its starter waits on.
    fn moved(&self, pid: u64) -> Option<Arc<Event>> {
        self.child.as_ref().filter(|c| c.process.pid == pid).map(|c| c.moved.clone())
    }

    /// Whether running streams have nobody to play them.
    pub fn lost(&self) -> bool {
        self.phase == Phase::Lost
    }

    /// Asks for a mixer if there is none; [`wake`] must follow, without the
    /// state's lock.
    pub fn want(&mut self) {
        if !self.attached() {
            self.phase = Phase::Starting;
        }
    }

    fn give_up(&mut self) {
        self.phase = Phase::Lost;
        self.failures = self.failures.wrapping_add(1);
        self.quick_deaths = 0;
    }
}

/// Starts the supervisor's thread.
pub fn init() {
    if fwcfg::has_flag("opos.fakes") {
        // The tests' host may be busy with other things.
        PROGRAM.lock().limit_ms = 10_000;
    }
    sched::spawn_with("audio", sched::SERVICE_PRIORITY, None, supervise);
}

/// Wakes the supervisor.
pub fn wake() {
    WORK.wake_all();
}

/// Whether `p` is the mixer the kernel started (it alone may run a thread
/// at the mixer's priority without asking).
pub fn is_mixer(p: &Process) -> bool {
    state::lock().mixer.child.as_ref().is_some_and(|c| c.process.pid == p.pid)
}

/// The process started as the mixer, while there is one.
pub fn started() -> Option<Arc<Process>> {
    state::lock().mixer.child.as_ref().map(|c| c.process.clone())
}

/// For the self-tests: starts `program` as the mixer from now on; returns
/// what was started before.
pub fn set_program(program: Program) -> Program {
    core::mem::replace(&mut *PROGRAM.lock(), program)
}

/// Waits until a mixer has the device open, starting one if there is none.
pub fn ensure() -> Result<(), NtStatus> {
    let failures = state::lock().mixer.failures;
    for _ in 0..=QUICK_DEATHS {
        {
            let mut st = state::lock();
            let m = &mut st.mixer;
            if m.attached() {
                return Ok(());
            }
            if m.failures != failures {
                return Err(DEVICE_NOT_READY);
            }
            m.want();
        }
        wake();
        // Quiet again without a mixer: it came and went. Ask again.
        wait(&READY, u32::MAX, || {
            let m = &state::lock().mixer;
            m.attached() || m.failures != failures || m.phase == Phase::Quiet
        })?;
    }
    Err(DEVICE_NOT_READY)
}

/// Whether `p` may open the mixer's devices, RENDER and MIXER.
pub fn may_play(p: &Arc<Process>) -> Result<(), NtStatus> {
    // The process may be faster than its starter, which has yet to say
    // that it is the one.
    wait(&READY, 2_000, || {
        let m = &state::lock().mixer;
        m.phase != Phase::Starting || m.child.is_some()
    })?;
    let test = fwcfg::has_flag("opos.fakes");
    match &state::lock().mixer.child {
        Some(c) if c.process.pid == p.pid => Ok(()),
        None if test => Ok(()),
        Some(_) if test => Err(SHARING_VIOLATION),
        _ => Err(ACCESS_DENIED),
    }
}

/// The supervisor: starts a mixer whenever one is wanted.
fn supervise() {
    loop {
        WORK.wait_until(|| state::lock().mixer.phase == Phase::Starting);
        let program = *PROGRAM.lock();
        if !run(&program) {
            give_up(&program);
        }
    }
}

/// Starts `program` as the mixer and sees it through to its end; false if
/// it never opened the device.
fn run(program: &Program) -> bool {
    let deadline = cpu::rdtsc().saturating_add(time::us_to_ticks(u64::from(program.limit_ms) * 1000));
    // Above every ordinary program: on a busy machine it would come too
    // late. It asks for the mixer's own priority once it runs.
    let process = match proc::spawn_at(program.name, program.args, sched::SERVICE_PRIORITY) {
        Ok(p) => p,
        Err(e) => {
            kwarn!("audio: starting {}: {}", program.name, name(e));
            return false;
        }
    };
    let pid = process.pid;
    let moved = Arc::new(Event::new(false, false));
    state::lock().mixer.child = Some(Child { process: process.clone(), moved: moved.clone() });
    READY.wake_all();
    let either = [Waitable::Event(moved), Waitable::Process(process.clone())];
    let next = |deadline| dispatcher::wait(&either, false, deadline, false, || false);
    let came = next(Some(deadline)) == Ok(dispatcher::WAIT_0) || state::lock().mixer.attached_by(pid);
    let mut ended = false;
    while came && !ended {
        let _ = next(None);
        ended = proc::wait_exit(&process, GRACE_MS).is_some();
        if !state::lock().mixer.attached_by(pid) {
            break;
        }
    }
    if !ended {
        proc::terminate(&process, UNSUCCESSFUL);
        let _ = proc::wait_exit(&process, 10_000);
    }
    // Its handles are closed, unless another process was given one.
    detach(pid);
    render::evict(pid);
    let child = state::lock().mixer.child.take();
    drop(child);
    came
}

/// No mixer comes: who waits for one, and the running streams, are told.
fn give_up(program: &Program) {
    let mut events = room_for_events();
    {
        let mut st = state::lock();
        if st.mixer.attached() {
            return;
        }
        st.mixer.give_up();
        st.events(&mut events);
    }
    kwarn!("audio: {} did not come up; nothing plays", program.name);
    tell_lost(events);
}

fn room_for_events() -> Vec<Arc<Event>> {
    Vec::with_capacity(abi::MAX_STREAMS)
}

fn tell_lost(events: Vec<Arc<Event>>) {
    READY.wake_all();
    for e in events {
        e.set();
    }
    wake_changed();
}

/// The handle to the mixer's device: whoever holds it is the mixer.
pub struct Mixer {
    pid: u64,
    /// Handles of rings made for the mixer, with their streams' ids, that
    /// no answer has told it of. One STREAMS at a time.
    untold: Mutex<Vec<(u32, u64)>>,
}

impl Mixer {
    pub fn attach(p: &Arc<Process>) -> Result<Mixer, NtStatus> {
        may_play(p)?;
        let arrived = {
            let mut st = state::lock();
            if st.mixer.attached() {
                return Err(SHARING_VIOLATION);
            }
            for s in &mut st.streams {
                if let Some(m) = &mut s.made {
                    m.given = 0;
                }
            }
            let m = &mut st.mixer;
            m.attached = Some((p.pid, cpu::rdtsc()));
            m.phase = Phase::Quiet;
            m.moved(p.pid)
        };
        if let Some(e) = arrived {
            e.set();
        }
        READY.wake_all();
        Ok(Mixer { pid: p.pid, untold: Mutex::new(Vec::new()) })
    }

    pub fn ioctl(&self, p: &Arc<Process>, code: u32, data: &[u8], reply: &mut [u8]) -> Result<usize, NtStatus> {
        // The rings' handles go to the mixer, not to whoever was given its
        // device.
        if p.pid != self.pid {
            return Err(ACCESS_DENIED);
        }
        match code {
            abi::STREAMS => {
                nothing(data)?;
                let room = reply.len().checked_sub(size_of::<abi::Streams>()).ok_or(INFO_LENGTH_MISMATCH)? / size_of::<abi::MixStream>();
                let (head, streams) = self.streams(p, room)?;
                put_list(reply, &head, &streams)
            }
            abi::DONE => {
                fits::<u32>(reply)?;
                let (head, records) = data.split_at_checked(size_of::<abi::Mixed>()).ok_or(INFO_LENGTH_MISMATCH)?;
                let mixed: abi::Mixed = get(head)?;
                if mixed.count as usize > abi::MAX_STREAMS {
                    return Err(INVALID_PARAMETER);
                }
                if records.len() != mixed.count as usize * size_of::<abi::StreamDone>() {
                    return Err(INFO_LENGTH_MISMATCH);
                }
                // A list that no answer can have given yet.
                if (serial().wrapping_sub(mixed.serial) as i32) < 0 {
                    return Err(INVALID_PARAMETER);
                }
                done(&mixed, records)?;
                put(reply, &serial())
            }
            _ => Err(INVALID_DEVICE_REQUEST),
        }
    }

    /// Every stream that has a format, at most `room` of them, each with
    /// the mixer's handle of its ring (made the first time).
    fn streams(&self, p: &Arc<Process>, room: usize) -> Result<(abi::Streams, Vec<abi::MixStream>), NtStatus> {
        let mut untold = self.untold.lock();
        let mut list = Vec::with_capacity(room.min(abi::MAX_STREAMS));
        loop {
            let serial = serial();
            let outputs = outputs();
            let missing: Vec<_> = {
                let st = state::lock();
                if st.playable().take(room).all(|(_, m)| m.given != 0) {
                    let head = answer(&st, serial, resolve(&outputs, st.chosen), room, &mut list);
                    drop(st);
                    // What it is not told of now, it never will be: the
                    // stream has ended.
                    for (id, handle) in untold.drain(..) {
                        if !list.iter().any(|s| s.id == id) {
                            take_back(p, handle);
                        }
                    }
                    return Ok((head, list));
                }
                st.playable().take(room).filter(|(_, m)| m.given == 0).map(|(s, m)| (s.id, m.section.clone())).collect()
            };
            for (id, section) in missing {
                let handle = give(p, section)?;
                untold.push((id, handle));
                if let Some(m) = state::lock().stream(id).and_then(|s| s.made.as_mut()) {
                    m.given = handle;
                }
            }
        }
    }
}

/// The answer to STREAMS, as things are; the streams go into `list`.
fn answer(st: &State, serial: u32, output: u32, room: usize, list: &mut Vec<abi::MixStream>) -> abi::Streams {
    list.extend(st.playable().take(room).map(|(s, m)| abi::MixStream {
        format: m.format,
        section: m.given,
        id: s.id,
        epoch: s.epoch,
        state: if s.running { abi::RUNNING } else { abi::STOPPED },
        reserved: 0,
        played: s.played,
        starved: s.starved,
        volume: s.volume,
        session: st.level_of(m.session),
    }));
    abi::Streams { serial, count: st.playable().count() as u32, master: st.master, output, reserved: 0 }
}

/// A pass has ended: positions and peaks, and every running stream's event.
fn done(mixed: &abi::Mixed, records: &[u8]) -> Result<(), NtStatus> {
    let mut events = room_for_events();
    {
        let mut st = state::lock();
        for r in records.chunks_exact(size_of::<abi::StreamDone>()) {
            let r: abi::StreamDone = get(r)?;
            // A stream that has gone, or was reset since, is passed over.
            let Some(s) = st.stream(r.id).filter(|s| s.made.is_some() && s.epoch == r.epoch) else { continue };
            // Only then: a stream that has nothing left was heard to its end
            // when it was, not later with every pass.
            if r.played > s.played {
                (s.played, s.time) = (r.played, mixed.time);
            }
            s.starved = s.starved.max(r.starved);
            s.peak = if s.running { r.peak } else { [0.0; 2] };
        }
        st.peak = mixed.peak.map(|p| state::louder(p, 0.0));
        st.settle(mixed.serial);
        st.events(&mut events);
    }
    for e in events {
        e.set();
    }
    SETTLED.wake_all();
    Ok(())
}

impl Drop for Mixer {
    fn drop(&mut self) {
        detach(self.pid);
    }
}

/// The mixer `pid` has closed its device, or has ended.
fn detach(pid: u64) {
    let mut events = room_for_events();
    let moved = {
        let mut st = state::lock();
        let Some((_, since)) = st.mixer.attached.filter(|a| a.0 == pid) else { return };
        let running = st.running() > 0;
        st.peak = [0.0; 2];
        for s in &mut st.streams {
            s.settling = None;
        }
        let m = &mut st.mixer;
        m.attached = None;
        // One that goes while nothing plays has done no harm.
        let quick = running && time::ticks_to_us(cpu::rdtsc().saturating_sub(since)) < QUICK_US;
        m.quick_deaths = if quick { m.quick_deaths + 1 } else { 0 };
        if m.quick_deaths >= QUICK_DEATHS {
            m.give_up();
        } else if running {
            m.phase = Phase::Starting;
        }
        let moved = m.moved(pid);
        if m.lost() {
            st.events(&mut events);
        }
        moved
    };
    if let Some(e) = moved {
        e.set();
    }
    SETTLED.wake_all();
    wake();
    tell_lost(events);
}
