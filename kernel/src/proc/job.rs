//! Job objects: groups of processes with limits and an end in common.
//!
//! A process is in at most one innermost job and in every job that one lies
//! in (jobs nest: a job without processes given a process that is in a job
//! already becomes a part of that job). A child starts in its parent's jobs
//! unless they let it leave. When the last handle to a job closes, the job
//! lives on in its processes, or ends them (KILL_ON_JOB_CLOSE).
//!
//! Measured on Windows: a job is signaled by NtTerminateJobObject only, and
//! stays so; processes it ends there send no message to the job's port; a
//! child too many is refused, not ended.

use super::dispatcher::Waitable;
use super::event::Event;
use super::{Process, terminate};
use crate::io::{Packet, Port};
use crate::mm::PAGE_SIZE;
use crate::ntstatus::*;
use crate::sync::SpinLock;
use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;
use core::sync::atomic::Ordering;

pub const LIMIT_ACTIVE_PROCESS: u32 = 0x8;
pub const LIMIT_PROCESS_MEMORY: u32 = 0x100;
pub const LIMIT_DIE_ON_UNHANDLED_EXCEPTION: u32 = 0x400;
pub const LIMIT_BREAKAWAY_OK: u32 = 0x800;
pub const LIMIT_SILENT_BREAKAWAY_OK: u32 = 0x1000;
pub const LIMIT_KILL_ON_JOB_CLOSE: u32 = 0x2000;

/// What a job sends to its completion port (JOB_OBJECT_MSG_*).
const MSG_ACTIVE_PROCESS_LIMIT: u64 = 3;
const MSG_ACTIVE_PROCESS_ZERO: u64 = 4;
const MSG_NEW_PROCESS: u64 = 6;
const MSG_EXIT_PROCESS: u64 = 7;
const MSG_ABNORMAL_EXIT_PROCESS: u64 = 8;

/// SEM_NOGPFAULTERRORBOX in a process's error mode.
const NO_FAULT_BOX: u32 = 2;

/// What a job allows its processes.
#[derive(Clone, Copy, Default)]
pub struct Limits {
    pub flags: u32,
    /// Most processes at once (LIMIT_ACTIVE_PROCESS).
    pub active: u32,
    /// Most bytes a process commits (LIMIT_PROCESS_MEMORY).
    pub process_memory: u64,
}

/// What a job's processes have used, those that ended included.
#[derive(Clone, Copy, Default)]
pub struct Accounting {
    /// Processor time in TSC ticks.
    pub user: u64,
    pub kernel: u64,
    pub faults: u64,
    /// Processes ever in the job, and in it now.
    pub total: u32,
    pub active: u32,
    /// The most memory a process, and all of them, committed, in bytes.
    pub peak_process: u64,
    pub peak_job: u64,
}

#[derive(Default)]
struct State {
    /// The job this one lies in.
    parent: Option<Arc<Job>>,
    /// The processes in it, those of the jobs in it included, oldest first.
    members: Vec<(u64, Weak<Process>)>,
    /// Of the processes that ended (`active` is not kept here).
    past: Accounting,
    limits: Limits,
    /// Where it sends its messages, and the key they carry.
    port: Option<(u64, Arc<Port>)>,
}

pub struct Job {
    state: SpinLock<State>,
    /// Signaled once the job was terminated.
    ended: Arc<Event>,
}

/// What the handles to a job refer to: with the last of them goes the job's
/// name, and its processes if it says so.
pub struct JobHandle(pub Arc<Job>);

impl Drop for JobHandle {
    fn drop(&mut self) {
        if self.0.limits().flags & LIMIT_KILL_ON_JOB_CLOSE != 0 {
            self.0.end_processes(SUCCESS);
        }
    }
}

/// A process's place among the jobs.
#[derive(Default)]
struct Place {
    /// The innermost job.
    job: Option<Arc<Job>>,
    /// Its job is ending it, which no message tells.
    ended_by_job: bool,
}

/// [`Place`] as a process keeps it.
pub struct Membership(SpinLock<Place>);

impl Membership {
    pub(super) fn new() -> Membership {
        Membership(SpinLock::new(Place::default()))
    }
}

/// Most jobs that lie in each other (measured on Windows: 100, and
/// ERROR_NOT_SUPPORTED for one more).
const DEEPEST: usize = 100;

impl Drop for Job {
    /// The jobs around it that go with it go one after the other, not each
    /// from within the one before, which would take a stack for all of them.
    fn drop(&mut self) {
        let mut next = self.state.lock().parent.take();
        while let Some(job) = next.and_then(Arc::into_inner) {
            next = job.state.lock().parent.take();
        }
    }
}

/// Held while processes join and leave and while jobs are changed, before
/// any of their own locks: the tree of jobs is seen whole.
static TREE: SpinLock<()> = SpinLock::new(());

impl Job {
    pub fn new() -> Arc<Job> {
        Arc::new(Job { state: SpinLock::new(State::default()), ended: Arc::new(Event::new(true, false)) })
    }

    pub fn waitable(&self) -> Waitable {
        Waitable::Event(self.ended.clone())
    }

    pub fn limits(&self) -> Limits {
        self.state.lock().limits
    }

    fn parent(&self) -> Option<Arc<Job>> {
        self.state.lock().parent.clone()
    }

    /// Sends message `message` about process `pid` to the job's port. (One
    /// that does not fit is lost, as Windows documents.)
    fn tell(&self, message: u64, pid: u64) {
        if let Some((key, port)) = &self.state.lock().port {
            let _ = port.post(Packet { key: *key, context: pid, status: SUCCESS, info: message });
        }
    }

    /// Sets the limits, for the processes in the job too.
    pub fn set_limits(&self, limits: Limits) {
        let members = {
            let _tree = TREE.lock();
            self.state.lock().limits = limits;
            self.processes()
        };
        for p in &members {
            apply_limits(p);
        }
    }

    /// Gives the job a port for its messages, which tell of the processes
    /// already in it first, or takes it away. A second one is refused.
    pub fn set_port(&self, port: Option<(u64, Arc<Port>)>) -> Result<(), NtStatus> {
        let _tree = TREE.lock();
        let old = {
            let mut state = self.state.lock();
            if port.is_some() && state.port.is_some() {
                return Err(INVALID_PARAMETER);
            }
            core::mem::replace(&mut state.port, port)
        };
        drop(old);
        for pid in self.process_ids() {
            self.tell(MSG_NEW_PROCESS, pid);
        }
        Ok(())
    }

    /// The ids of the processes in the job.
    pub fn process_ids(&self) -> Vec<u64> {
        self.state.lock().members.iter().map(|(pid, _)| *pid).collect()
    }

    /// The processes in the job.
    fn processes(&self) -> Vec<Arc<Process>> {
        self.state.lock().members.iter().filter_map(|(_, p)| p.upgrade()).collect()
    }

    pub fn accounting(&self) -> Accounting {
        let (members, mut a) = {
            let _tree = TREE.lock();
            (self.processes(), self.state.lock().past)
        };
        a.active = members.len() as u32;
        let mut together = 0;
        for p in &members {
            let (times, (faults, peak)) = (p.times(), p.aspace.faults_and_peak());
            a.user += times.user;
            a.kernel += times.kernel;
            a.faults += faults;
            a.peak_process = a.peak_process.max(peak);
            together += peak;
        }
        a.peak_job = a.peak_job.max(together);
        a
    }

    /// NtTerminateJobObject: ends every process in the job with `status`.
    pub fn terminate(&self, status: NtStatus) {
        self.end_processes(status);
        self.ended.set();
    }

    /// Ends the job's processes. One that was starting a child may have
    /// added it meanwhile, so this goes on until none is left to end; a
    /// process that is ending starts no more (see [`join_as_child`]).
    fn end_processes(&self, status: NtStatus) {
        loop {
            let running = {
                let _tree = TREE.lock();
                let mut running = self.processes();
                running.retain(|p| !p.is_terminating());
                for p in &running {
                    p.job.0.lock().ended_by_job = true;
                }
                running
            };
            if running.is_empty() {
                return;
            }
            for p in &running {
                terminate(p, status);
            }
        }
    }
}

/// `job` and the jobs it lies in, innermost first.
fn chain(job: Option<Arc<Job>>) -> impl Iterator<Item = Arc<Job>> {
    core::iter::successors(job, |job| job.parent())
}

/// Whether `p` is in `job`, or in any job if that is None.
pub fn contains(job: Option<&Arc<Job>>, p: &Process) -> bool {
    let _tree = TREE.lock();
    let innermost = p.job.0.lock().job.clone();
    match job {
        Some(job) => chain(innermost).any(|j| Arc::ptr_eq(&j, job)),
        None => innermost.is_some(),
    }
}

/// The innermost job `p` is in.
pub fn of(p: &Process) -> Option<Arc<Job>> {
    let _tree = TREE.lock();
    p.job.0.lock().job.clone()
}

/// Puts `p` into `job` (NtAssignProcessToJobObject): fine if it is in it
/// already, refused if its own job is neither around `job` nor can be.
pub fn assign(job: &Arc<Job>, p: &Arc<Process>) -> Result<(), NtStatus> {
    {
        let _tree = TREE.lock();
        assign_locked(job, p)?;
    }
    apply_limits(p);
    Ok(())
}

fn assign_locked(job: &Arc<Job>, p: &Arc<Process>) -> Result<(), NtStatus> {
    if p.is_terminating() {
        return Err(ACCESS_DENIED);
    }
    let innermost = p.job.0.lock().job.clone();
    if chain(innermost.clone()).any(|j| Arc::ptr_eq(&j, job)) {
        return Ok(());
    }
    // The jobs it is new to: `job` and those around it, up to its own.
    let mut joined = Vec::new();
    let mut inside = false;
    for j in chain(Some(job.clone())) {
        if innermost.as_ref().is_some_and(|own| Arc::ptr_eq(own, &j)) {
            inside = true;
            break;
        }
        joined.push(j);
    }
    let nests = innermost.is_some() && !inside;
    if nests && (joined.len() != 1 || !job.state.lock().members.is_empty()) {
        return Err(ACCESS_DENIED);
    }
    if nests && chain(innermost.clone()).count() >= DEEPEST {
        return Err(NOT_SUPPORTED);
    }
    for j in &joined {
        let full = {
            let mut state = j.state.lock();
            state.members.try_reserve(1).map_err(|_| INSUFFICIENT_RESOURCES)?;
            state.limits.flags & LIMIT_ACTIVE_PROCESS != 0 && state.members.len() >= state.limits.active as usize
        };
        if full {
            j.tell(MSG_ACTIVE_PROCESS_LIMIT, 0);
            return Err(QUOTA_EXCEEDED);
        }
    }
    if nests {
        job.state.lock().parent = innermost;
    }
    for j in &joined {
        {
            let mut state = j.state.lock();
            state.members.push((p.pid, Arc::downgrade(p)));
            state.past.total += 1;
        }
        j.tell(MSG_NEW_PROCESS, p.pid);
    }
    p.job.0.lock().job = Some(job.clone());
    Ok(())
}

/// Puts `child`, which has not run, into the jobs of `parent`, but for those
/// that let it leave: silently, or because the parent asked for `breakaway`
/// (refused if the innermost job does not allow that), then into `also`, in
/// turn. A parent that is ending gets no more children.
pub fn join_as_child(child: &Arc<Process>, parent: &Process, breakaway: bool, also: &[Arc<JobHandle>]) -> Result<(), NtStatus> {
    {
        let _tree = TREE.lock();
        let leaves = |flags: u32| flags & LIMIT_SILENT_BREAKAWAY_OK != 0 || breakaway && flags & LIMIT_BREAKAWAY_OK != 0;
        let innermost = parent.job.0.lock().job.clone();
        if breakaway && innermost.as_ref().is_some_and(|j| !leaves(j.limits().flags)) {
            return Err(ACCESS_DENIED);
        }
        if let Some(job) = chain(innermost).find(|j| !leaves(j.limits().flags)) {
            assign_locked(&job, child)?;
        }
        for job in also {
            assign_locked(&job.0, child)?;
        }
        if parent.is_terminating() {
            return Err(PROCESS_IS_TERMINATING);
        }
    }
    apply_limits(child);
    Ok(())
}

/// Makes the limits of all of `p`'s jobs hold for it.
fn apply_limits(p: &Process) {
    let (mut bytes, mut flags) = (u64::MAX, 0);
    {
        let _tree = TREE.lock();
        let innermost = p.job.0.lock().job.clone();
        for job in chain(innermost) {
            let limits = job.limits();
            flags |= limits.flags;
            if limits.flags & LIMIT_PROCESS_MEMORY != 0 {
                bytes = bytes.min(limits.process_memory);
            }
        }
        p.aspace.set_own_limit(bytes / PAGE_SIZE);
    }
    if flags & LIMIT_DIE_ON_UNHANDLED_EXCEPTION != 0 {
        p.hard_error_mode.fetch_or(NO_FAULT_BOX, Ordering::Relaxed);
    }
}

/// `p` has ended with `status`: its jobs keep what it used and tell their
/// ports. (It still counts as in them for NtIsProcessInJob, as on Windows.)
pub(super) fn left(p: &Process, status: NtStatus) {
    let _tree = TREE.lock();
    let (innermost, silent) = {
        let place = p.job.0.lock();
        (place.job.clone(), place.ended_by_job)
    };
    if innermost.is_none() {
        return;
    }
    let (times, (faults, peak)) = (p.times(), p.aspace.faults_and_peak());
    for job in chain(innermost) {
        let empty = {
            let mut state = job.state.lock();
            state.members.retain(|(pid, _)| *pid != p.pid);
            let past = &mut state.past;
            past.user += times.user;
            past.kernel += times.kernel;
            past.faults += faults;
            past.peak_process = past.peak_process.max(peak);
            past.peak_job = past.peak_job.max(peak);
            state.members.is_empty()
        };
        if !silent {
            job.tell(if is_abnormal(status) { MSG_ABNORMAL_EXIT_PROCESS } else { MSG_EXIT_PROCESS }, p.pid);
        }
        if empty {
            job.tell(MSG_ACTIVE_PROCESS_ZERO, 0);
        }
    }
}

/// Whether a process that ends with `status` ended abnormally: the exception
/// codes that Windows documents for the message.
fn is_abnormal(status: NtStatus) -> bool {
    matches!(
        status as u32,
        0x4000_0015
            | 0x8000_0001..=0x8000_0004
            | 0xC000_0005
            | 0xC000_0006
            | 0xC000_001D
            | 0xC000_0025
            | 0xC000_0026
            | 0xC000_008C..=0xC000_0096
            | 0xC000_00FD
            | 0xC000_013A
    )
}
