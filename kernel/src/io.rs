//! Asynchronous I/O as NT does it: the signal state of file objects, I/O
//! requests that complete later, and I/O completion ports.
//!
//! Every file object (an open disk file, a pipe end, a console handle, the
//! null device) has a [`FileIo`]: an event that is cleared when an I/O on
//! it starts and set when one completes (so a file handle is a waitable
//! object), whether it was opened for synchronous I/O, and the completion
//! port it is bound to.
//!
//! An I/O call describes how it reports its end in a [`Completion`]: the
//! caller's IO_STATUS_BLOCK, its event, its APC routine (ReadFileEx and
//! WriteFileEx) or the file's completion port. As on Windows, completing
//! writes the status block, sets the caller's event (or, without one, the
//! file object's event), then queues the APC to the thread that started the
//! I/O, or a packet to the port. A call that fails at once does none of
//! that: it only returns its error.
//!
//! Requests that cannot complete at once (named-pipe reads waiting for
//! data, writes beyond a pipe's quota, ConnectNamedPipe) become an [`Irp`]
//! held by whatever will complete it (its [`Owner`]). Whoever completes it
//! copies the data into the issuing process's memory (from any thread, of
//! any process: see `AddressSpace::write_bytes`). A thread waiting on a
//! file opened for synchronous I/O waits for its request to complete.
//! Pending requests can be cancelled (CancelIo, CancelIoEx), and are when
//! the thread that started them ends (unless the file is bound to a
//! completion port: that I/O belongs to no thread, as on Windows since
//! Vista) or when their process ends.
//!
//! A completion port is a queue of packets (key, context, status,
//! information). It is also a dispatcher object, signaled while packets are
//! queued (a wait does not take one). Threads take packets with
//! NtRemoveIoCompletion(Ex); when the last handle to the port closes,
//! threads waiting there return STATUS_ABANDONED_WAIT_0.

use crate::mm::{PAGE_SIZE, pmm, room, uaccess};
use crate::ntstatus::*;
use crate::proc::Process;
use crate::proc::apc;
use crate::proc::dispatcher::{self, DCell, Header, Waitable};
use crate::proc::event::Event;
use crate::sched::{Thread, WaitQueue, WaitResult};
use crate::sync::SpinLock;
use alloc::collections::VecDeque;
use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};

/// FILE_SKIP_COMPLETION_PORT_ON_SUCCESS: an I/O that succeeds at once
/// queues no packet.
pub const SKIP_COMPLETION_PORT_ON_SUCCESS: u32 = 1;
/// FILE_SKIP_SET_EVENT_ON_HANDLE: completions leave the file object's event
/// alone.
pub const SKIP_SET_EVENT_ON_HANDLE: u32 = 2;
/// FILE_SKIP_SET_USER_EVENT_ON_FAST_IO (accepted, no effect here).
pub const SKIP_SET_USER_EVENT_ON_FAST_IO: u32 = 4;

/// Most packets one port holds.
pub const MAX_PACKETS: usize = 1 << 20;

/// The I/O state of one file object.
pub struct FileIo {
    /// Cleared when an I/O starts, set when one completes (unless the
    /// caller gave an event of its own). Starts signaled, as on Windows.
    pub event: Arc<Event>,
    /// Opened for synchronous I/O (FILE_SYNCHRONOUS_IO_ALERT or _NONALERT):
    /// calls wait for their I/O, and reads and writes move the file
    /// position.
    synchronous: AtomicBool,
    /// The completion port and key (FileCompletionInformation).
    port: SpinLock<Option<(Arc<Port>, u64)>>,
    /// FILE_SKIP_* notification modes (SetFileCompletionNotificationModes).
    notify: AtomicU32,
}

impl FileIo {
    pub fn new(synchronous: bool) -> Self {
        Self { event: Arc::new(Event::new(true, true)), synchronous: AtomicBool::new(synchronous), port: SpinLock::new(None), notify: AtomicU32::new(0) }
    }

    pub fn is_synchronous(&self) -> bool {
        self.synchronous.load(Ordering::Relaxed)
    }

    pub fn set_synchronous(&self, synchronous: bool) {
        self.synchronous.store(synchronous, Ordering::Relaxed);
    }

    /// Binds the file to `port` with `key`; a file is bound once, and only
    /// one opened for asynchronous I/O (STATUS_INVALID_PARAMETER otherwise,
    /// as on Windows).
    pub fn bind(&self, port: Arc<Port>, key: u64) -> Result<(), NtStatus> {
        let mut b = self.port.lock();
        if b.is_some() || self.is_synchronous() {
            return Err(INVALID_PARAMETER);
        }
        *b = Some((port, key));
        Ok(())
    }

    pub fn port(&self) -> Option<(Arc<Port>, u64)> {
        self.port.lock().clone()
    }

    pub fn is_bound(&self) -> bool {
        self.port.lock().is_some()
    }

    /// Adds notification modes (they cannot be taken back).
    pub fn add_notify(&self, flags: u32) {
        self.notify.fetch_or(flags, Ordering::Relaxed);
    }

    pub fn notify(&self) -> u32 {
        self.notify.load(Ordering::Relaxed)
    }

    /// Identifies the file object (for cancelling its requests).
    pub fn id(&self) -> usize {
        self as *const Self as usize
    }
}

/// How one I/O call reports that it is done.
pub struct Completion {
    /// The caller's IO_STATUS_BLOCK.
    pub iosb: u64,
    event: Option<Arc<Event>>,
    file_event: Arc<Event>,
    /// Set the file object's event when no event was given.
    set_file_event: bool,
    /// A synchronous file object: its event is set even when the caller
    /// gave one.
    synchronous: bool,
    /// The APC routine and its context (ReadFileEx, WriteFileEx).
    apc: Option<(u64, u64)>,
    /// The completion port, key and context (the caller's ApcContext, its
    /// OVERLAPPED). None without a port, or with a context of 0 (an
    /// OVERLAPPED whose event has its low bit set).
    port: Option<(Arc<Port>, u64, u64)>,
    skip_port_on_success: bool,
    thread: Weak<Thread>,
    /// The process whose status block it is.
    process: Weak<Process>,
}

impl Completion {
    /// The completion of an I/O on `file` started by the running thread.
    /// `event` is the caller's event (already referenced and reset). Fails
    /// with STATUS_INVALID_PARAMETER for an APC routine on a file bound to
    /// a port. Clears the file object's event: the I/O starts.
    pub fn start(file: &FileIo, event: Option<Arc<Event>>, apc_routine: u64, apc_context: u64, iosb: u64) -> Result<Completion, NtStatus> {
        let port = file.port();
        if apc_routine != 0 && port.is_some() {
            return Err(INVALID_PARAMETER);
        }
        let notify = file.notify();
        let c = Completion {
            iosb,
            event,
            file_event: file.event.clone(),
            set_file_event: notify & SKIP_SET_EVENT_ON_HANDLE == 0 || file.is_synchronous(),
            synchronous: file.is_synchronous(),
            apc: (apc_routine != 0).then_some((apc_routine, apc_context)),
            port: port.filter(|_| apc_context != 0).map(|(p, key)| (p, key, apc_context)),
            skip_port_on_success: notify & SKIP_COMPLETION_PORT_ON_SUCCESS != 0,
            thread: Arc::downgrade(&crate::sched::current()),
            process: crate::proc::current_process().as_ref().map_or_else(Weak::new, Arc::downgrade),
        };
        file.event.reset();
        Ok(c)
    }

    /// Reports the end of the I/O: writes the status block (into the
    /// running process's memory if `space` is None), sets the events and
    /// queues the APC or the port packet. `at_once`: the call that started
    /// the I/O returns this status itself (it never returned
    /// STATUS_PENDING), which matters for FILE_SKIP_COMPLETION_PORT_ON_SUCCESS.
    ///
    /// An I/O that completes later on a file bound to a port, without an
    /// event of the caller's, is finished by the thread that takes its
    /// packet: as on Windows, its status block is written and the file
    /// object signaled only then.
    ///
    /// Returns the status the call that started the I/O returns when it
    /// completes it at once: `status`, except that a warning (a message
    /// longer than the buffer, say) on a file bound to a port is reported
    /// as STATUS_PENDING, as Windows does (the result is in the packet).
    ///
    /// An error the call returns at once queues no APC and no packet, as on
    /// Windows; on a file opened for asynchronous I/O it does not even
    /// write the status block or set the events (on a synchronous one it
    /// does).
    pub fn finish(&self, space: Option<&crate::mm::aspace::AddressSpace>, status: NtStatus, info: u64, at_once: bool) -> NtStatus {
        let failed = at_once && (status as u32) >> 30 == 3;
        if failed && !self.synchronous {
            return status;
        }
        if !at_once && self.event.is_none() && self.apc.is_none() {
            if let Some((port, key, context)) = &self.port {
                let rest = Deferred { process: self.process.clone(), iosb: self.iosb, file_event: self.set_file_event.then(|| self.file_event.clone()) };
                let _ = port.post_with(Packet { key: *key, context: *context, status, info }, Some(rest));
                return PENDING;
            }
        }
        let block = status_block(status, info);
        // A status block freed or protected meanwhile is the caller's
        // mistake; the rest of the completion still happens.
        if self.iosb != 0 {
            let _ = match space {
                None => uaccess::copy_to_user(self.iosb, &block),
                Some(s) => s.write_bytes(self.iosb, &block),
            };
        }
        if failed {
            self.set_events();
            return status;
        }
        self.finish_events(status, info, at_once);
        let warning = status < 0 && (status as u32) >> 30 == 2;
        if at_once && warning && self.port.is_some() { PENDING } else { status }
    }

    /// The caller's event, or the file object's.
    fn set_events(&self) {
        match &self.event {
            Some(e) => {
                e.set();
                if self.synchronous {
                    self.file_event.set();
                }
            }
            None if self.set_file_event => {
                self.file_event.set();
            }
            None => {}
        }
    }

    /// The events, APC and packet of [`finish`](Self::finish).
    fn finish_events(&self, status: NtStatus, info: u64, at_once: bool) {
        self.set_events();
        if let Some((routine, context)) = self.apc {
            if let Some(t) = self.thread.upgrade() {
                // A thread that has ended gets no APC (as on Windows).
                let _ = apc::queue(&t, apc::Apc { routine, arguments: [context, self.iosb, 0], timer: 0 });
            }
        } else if let Some((port, key, context)) = &self.port {
            if !(at_once && status == SUCCESS && self.skip_port_on_success) {
                let _ = port.post(Packet { key: *key, context: *context, status, info });
            }
        }
    }
}

/// An IO_STATUS_BLOCK's bytes.
fn status_block(status: NtStatus, info: u64) -> [u8; 16] {
    let mut block = [0u8; 16];
    block[..8].copy_from_slice(&u64::from(status as u32).to_le_bytes());
    block[8..].copy_from_slice(&info.to_le_bytes());
    block
}

/// The part of a completion left to the thread that takes its packet.
pub struct Deferred {
    process: Weak<Process>,
    iosb: u64,
    file_event: Option<Arc<Event>>,
}

impl Deferred {
    fn run(&self, p: &Packet) {
        if self.iosb != 0 {
            if let Some(process) = self.process.upgrade() {
                let _ = process.aspace.write_bytes(self.iosb, &status_block(p.status, p.info));
            }
        }
        if let Some(e) = &self.file_event {
            e.set();
        }
    }
}

/// What holds a pending request until it completes.
pub trait Owner: Send + Sync {
    /// Takes `irp` out of whatever queue it waits in. False if it is no
    /// longer there (it is being completed).
    fn withdraw(&self, irp: &Arc<Irp>) -> bool;
}

enum State {
    /// Waiting; the owner, once the request is queued somewhere, and
    /// whether a cancel came before it was (the call that queues it then
    /// cancels it, see [`Irp::cancel_if_requested`]).
    Pending(Option<Weak<dyn Owner>>, bool),
    /// Taken by the thread that completes it, which is still writing the
    /// data, the status block and the events.
    Completing,
    Done(NtStatus, u64),
}

/// An I/O request that may complete after the call that started it.
pub struct Irp {
    pub completion: Completion,
    process: Weak<Process>,
    thread: Weak<Thread>,
    /// The file object ([`FileIo::id`]).
    file: usize,
    /// The I/O belongs to no thread (the file was bound to a completion
    /// port, or the caller asked for it).
    agnostic: bool,
    /// The caller's buffer (reads write their data there).
    pub buffer: u64,
    pub length: usize,
    state: SpinLock<State>,
    /// Where the starting thread waits for a synchronous file's request.
    done: WaitQueue,
    /// The data of a request made by the kernel itself (no process).
    kernel_data: SpinLock<Vec<u8>>,
}

/// The most requests that wait for changes of one thing (a watched directory
/// or key). A process may have any number of requests in all, as long as there
/// is memory, and these end only when something happens.
pub const MOST_WAITING: usize = 4096;

impl Irp {
    /// A request of the running thread on `file`, listed in its process
    /// (so it can be cancelled) until it completes or is dropped with
    /// [`discard`](Self::discard).
    pub fn new(p: &Arc<Process>, file: &FileIo, completion: Completion, buffer: u64, length: usize) -> Result<Arc<Irp>, NtStatus> {
        Self::listed(p, file, completion, buffer, length, file.is_bound())
    }

    /// Like [`new`](Self::new); an `agnostic` one outlives the running thread.
    pub fn listed(p: &Arc<Process>, file: &FileIo, completion: Completion, buffer: u64, length: usize, agnostic: bool) -> Result<Arc<Irp>, NtStatus> {
        let irp = Arc::new(Irp {
            completion,
            process: Arc::downgrade(p),
            thread: Arc::downgrade(&crate::sched::current()),
            file: file.id(),
            agnostic,
            buffer,
            length,
            state: SpinLock::new(State::Pending(None, false)),
            done: WaitQueue::new(),
            kernel_data: SpinLock::new(Vec::new()),
        });
        let mut list = p.io.lock();
        let len = list.len() + 1;
        // The requests themselves take memory too. It is asked for when the
        // list grows, not for each: most requests find room.
        let requests = (2 * len * size_of::<Irp>()).div_ceil(PAGE_SIZE as usize);
        if len > list.capacity() && !pmm::user_headroom(requests) || !room(&mut list, len) {
            return Err(INSUFFICIENT_RESOURCES);
        }
        list.push(irp.clone());
        Ok(irp)
    }

    /// A request of the kernel's own (the self-tests) for `length` bytes on
    /// `file`: no status block, no event; a read's data is kept for
    /// [`kernel_data`](Self::kernel_data).
    pub fn detached(file: &FileIo, length: usize) -> Arc<Irp> {
        let completion = Completion {
            iosb: 0,
            event: None,
            file_event: file.event.clone(),
            set_file_event: true,
            synchronous: file.is_synchronous(),
            apc: None,
            port: file.port().map(|(p, key)| (p, key, 1)),
            skip_port_on_success: false,
            thread: Weak::new(),
            process: Weak::new(),
        };
        Arc::new(Irp {
            completion,
            process: Weak::new(),
            thread: Weak::new(),
            file: file.id(),
            agnostic: true,
            buffer: 0,
            length,
            state: SpinLock::new(State::Pending(None, false)),
            done: WaitQueue::new(),
            kernel_data: SpinLock::new(Vec::new()),
        })
    }

    /// The process that made the request (None for the kernel's own, or
    /// once it has ended).
    pub fn process(&self) -> Option<Arc<Process>> {
        self.process.upgrade()
    }

    /// The data a [`detached`](Self::detached) read received.
    pub fn kernel_data(&self) -> Vec<u8> {
        self.kernel_data.lock().clone()
    }

    /// Records who holds the pending request (for cancelling it).
    pub fn set_owner(&self, owner: Weak<dyn Owner>) {
        if let State::Pending(o, _) = &mut *self.state.lock() {
            *o = Some(owner);
        }
    }

    /// The request failed before it started (or completed in the call
    /// that started it, with [`complete_here`](Self::complete_here)): it
    /// leaves its process's list without completing.
    pub fn discard(self: &Arc<Self>) {
        *self.state.lock() = State::Done(UNSUCCESSFUL, 0);
        self.unlist();
    }

    fn unlist(self: &Arc<Self>) {
        if let Some(p) = self.process.upgrade() {
            p.io.lock().retain(|x| !Arc::ptr_eq(x, self));
        }
    }

    /// Takes the request for completing; false if it is already done or
    /// being completed.
    fn take(&self) -> bool {
        let mut s = self.state.lock();
        if !matches!(*s, State::Pending(..)) {
            return false;
        }
        *s = State::Completing;
        true
    }

    /// The completion is reported: only now may the thread that waits for
    /// the request (a synchronous file's) return to its caller, whose
    /// buffer and status block have been written.
    fn done(&self, status: NtStatus, info: u64) {
        *self.state.lock() = State::Done(status, info);
        self.done.wake_all();
    }

    /// Completes the request from any thread: `data` (a read's bytes) goes
    /// into the caller's buffer, then the completion is reported. Returns
    /// false if it was done already.
    pub fn complete(self: &Arc<Self>, status: NtStatus, data: &[u8], info: u64) -> bool {
        if !self.take() {
            return false;
        }
        test_hold();
        self.unlist();
        if let Some(p) = self.process.upgrade() {
            if !data.is_empty() {
                let _ = p.aspace.write_bytes(self.buffer, data);
            }
            let _ = self.completion.finish(Some(&p.aspace), status, info, false);
        } else if self.completion.iosb == 0 {
            self.kernel_data.lock().extend_from_slice(data);
            self.completion.finish_events(status, info, false);
        }
        self.done(status, info);
        true
    }

    /// Completes the request in the call that started it (by the running
    /// thread, in its own process; the data is already in place). Returns
    /// the status the call returns (see [`Completion::finish`]).
    pub fn complete_here(self: &Arc<Self>, status: NtStatus, info: u64) -> NtStatus {
        if !self.take() {
            return status;
        }
        self.unlist();
        let r = self.completion.finish(None, status, info, true);
        self.done(status, info);
        r
    }

    /// The final status and information, once done.
    pub fn result(&self) -> Option<(NtStatus, u64)> {
        match *self.state.lock() {
            State::Done(s, i) => Some((s, i)),
            State::Pending(..) | State::Completing => None,
        }
    }

    /// Cancels the request if it is still pending: it completes with
    /// STATUS_CANCELLED. A request not queued anywhere yet (its call is
    /// still on its way) is marked, and cancelled by that call once it
    /// has queued it.
    pub fn cancel(self: &Arc<Self>) {
        let owner = match &mut *self.state.lock() {
            State::Pending(Some(o), _) => o.clone(),
            State::Pending(None, requested) => {
                *requested = true;
                return;
            }
            State::Completing | State::Done(..) => return,
        };
        if let Some(o) = owner.upgrade() {
            if o.withdraw(self) {
                self.complete(CANCELLED, &[], 0);
            }
        }
    }

    /// For the call that queued the request (left it pending): cancels it
    /// now if a cancel came while it was on its way.
    pub fn cancel_if_requested(self: &Arc<Self>) {
        if matches!(*self.state.lock(), State::Pending(_, true)) {
            self.cancel();
        }
    }

    /// Waits for the request (a synchronous file's I/O). If the thread is
    /// told to end meanwhile, the request is cancelled and
    /// STATUS_THREAD_IS_TERMINATING returned.
    pub fn wait(self: &Arc<Self>) -> Result<(NtStatus, u64), NtStatus> {
        let r = self.done.wait_timeout(|| self.result().is_some(), None, crate::proc::current_killed);
        if r == WaitResult::Satisfied {
            return Ok(self.result().unwrap_or((UNSUCCESSFUL, 0)));
        }
        self.cancel();
        Err(THREAD_IS_TERMINATING)
    }

    fn of_thread(&self, t: &Arc<Thread>) -> bool {
        core::ptr::eq(self.thread.as_ptr(), Arc::as_ptr(t))
    }
}

/// Self-test hook: microseconds a completion waits after taking its
/// request and before writing anything (0 = none), so a test can look at
/// the request in that state every time.
static TEST_COMPLETE_HOLD_US: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);

pub fn set_test_complete_hold(us: u64) {
    TEST_COMPLETE_HOLD_US.store(us, core::sync::atomic::Ordering::Relaxed);
}

fn test_hold() {
    let us = TEST_COMPLETE_HOLD_US.load(core::sync::atomic::Ordering::Relaxed);
    if us != 0 {
        let end = crate::arch::cpu::rdtsc().saturating_add(crate::time::us_to_ticks(us));
        while crate::arch::cpu::rdtsc() < end {
            core::hint::spin_loop();
        }
    }
}

/// The pending requests of `p` that `select` picks.
fn pending(p: &Arc<Process>, select: impl Fn(&Irp) -> bool) -> Vec<Arc<Irp>> {
    p.io.lock().iter().filter(|i| select(i)).cloned().collect()
}

/// CancelIo: the running thread's requests on file `file`.
pub fn cancel_file_of_thread(p: &Arc<Process>, file: usize) {
    let me = crate::sched::current();
    for irp in pending(p, |i| i.file == file && i.of_thread(&me)) {
        irp.cancel();
    }
}

/// CancelIoEx: the requests on `file` (all, or those with status block
/// `iosb`); false if there were none.
pub fn cancel_file(p: &Arc<Process>, file: usize, iosb: Option<u64>) -> bool {
    let list = pending(p, |i| i.file == file && iosb.is_none_or(|b| i.completion.iosb == b) && i.result().is_none());
    let found = !list.is_empty();
    for irp in list {
        irp.cancel();
    }
    found
}

/// CancelSynchronousIo: what thread `t` of `p` waits for on files opened for
/// synchronous I/O (all, or the request with status block `iosb`); false if
/// there was nothing.
pub fn cancel_synchronous(p: &Arc<Process>, t: &Arc<Thread>, iosb: Option<u64>) -> bool {
    let list = pending(p, |i| i.completion.synchronous && i.of_thread(t) && iosb.is_none_or(|b| i.completion.iosb == b) && i.result().is_none());
    let found = !list.is_empty();
    for irp in list {
        irp.cancel();
    }
    found
}

/// A thread ends: its requests are cancelled, except those on files bound
/// to a completion port.
pub fn thread_ending(p: &Arc<Process>, t: &Arc<Thread>) {
    for irp in pending(p, |i| i.of_thread(t) && !i.agnostic) {
        irp.cancel();
    }
}

/// A process ends: all its requests are cancelled.
pub fn process_ending(p: &Arc<Process>) {
    for irp in pending(p, |_| true) {
        irp.cancel();
    }
}

// ------------------------------------------------------------ ports ----

/// One completion packet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Packet {
    pub key: u64,
    pub context: u64,
    pub status: NtStatus,
    pub info: u64,
}

/// An I/O completion port.
pub struct Port {
    /// Signaled while packets are queued (signal = how many).
    pub header: DCell<Header>,
    packets: DCell<VecDeque<(Packet, Option<Deferred>)>>,
    removers: WaitQueue,
    /// The last handle to the port was closed.
    closed: AtomicBool,
}

/// The object a port handle refers to: when the last handle goes, the port
/// closes (threads still waiting give up), though files bound to it keep
/// it alive.
pub struct PortHandle(pub Arc<Port>);

impl Drop for PortHandle {
    fn drop(&mut self) {
        self.0.closed.store(true, Ordering::Release);
        self.0.removers.wake_all();
    }
}

impl Port {
    pub fn new() -> Arc<Port> {
        Arc::new(Port { header: DCell::new(Header::new(0)), packets: DCell::new(VecDeque::new()), removers: WaitQueue::new(), closed: AtomicBool::new(false) })
    }

    /// Queues a packet (NtSetIoCompletion, or a completed I/O).
    pub fn post(self: &Arc<Self>, packet: Packet) -> Result<(), NtStatus> {
        self.post_with(packet, None)
    }

    /// Queues a packet whose I/O the taker finishes (see
    /// [`Completion::finish`]).
    fn post_with(self: &Arc<Self>, packet: Packet, rest: Option<Deferred>) -> Result<(), NtStatus> {
        if !crate::mm::pmm::user_headroom(1) {
            return Err(INSUFFICIENT_RESOURCES);
        }
        {
            let mut g = dispatcher::lock();
            let q = self.packets.get(&mut g);
            if q.len() >= MAX_PACKETS || q.try_reserve(1).is_err() {
                return Err(INSUFFICIENT_RESOURCES);
            }
            q.push_back((packet, rest));
            let n = q.len() as i32;
            self.header.get(&mut g).signal = n;
            dispatcher::wake_waiters(&mut g, &Waitable::Port(self.clone()));
        }
        self.removers.wake_all();
        Ok(())
    }

    /// Takes up to `max` packets (at least one), waiting until there are
    /// some, until TSC `deadline`, until the port closes
    /// (STATUS_ABANDONED_WAIT_0) or, for an `alertable` wait, until user
    /// APCs are queued (STATUS_USER_APC). STATUS_TIMEOUT when the deadline
    /// passes; STATUS_THREAD_IS_TERMINATING when the thread must end.
    pub fn remove(&self, max: usize, deadline: Option<u64>, alertable: bool) -> Result<Vec<Packet>, NtStatus> {
        let mut out = Vec::new();
        out.try_reserve_exact(max.clamp(1, 1024)).map_err(|_| INSUFFICIENT_RESOURCES)?;
        let apc = || alertable && apc::pending();
        let closed = || self.closed.load(Ordering::Acquire);
        // A suspended thread takes nothing until it is resumed (the resume
        // wakes it to look again): another thread gets the packets, as on
        // Windows.
        let me = crate::sched::current();
        let suspended = || crate::proc::is_suspended(&me);
        let mut taken: Vec<(Packet, Option<Deferred>)> = Vec::new();
        taken.try_reserve_exact(out.capacity()).map_err(|_| INSUFFICIENT_RESOURCES)?;
        let r = self.removers.wait_timeout(
            || {
                let mut g = dispatcher::lock();
                let q = self.packets.get(&mut g);
                if q.is_empty() || suspended() {
                    return false;
                }
                let n = q.len().min(max).min(taken.capacity());
                taken.extend(q.drain(..n));
                let left = q.len() as i32;
                self.header.get(&mut g).signal = left;
                true
            },
            deadline,
            || crate::proc::current_killed() || closed() || apc(),
        );
        // Another taker may be waiting for what this one left.
        if r != WaitResult::Satisfied || self.queued() > 0 {
            self.removers.wake_all();
        }
        // The I/O of a taken packet is finished here, by its taker.
        for (p, rest) in taken {
            if let Some(rest) = rest {
                rest.run(&p);
            }
            out.push(p);
        }
        match r {
            WaitResult::Satisfied => Ok(out),
            WaitResult::TimedOut => Err(TIMEOUT),
            WaitResult::Interrupted if crate::proc::current_killed() => Err(THREAD_IS_TERMINATING),
            WaitResult::Interrupted if closed() => Err(ABANDONED_WAIT_0),
            WaitResult::Interrupted => Err(USER_APC),
        }
    }

    /// Packets queued.
    pub fn queued(&self) -> usize {
        let mut g = dispatcher::lock();
        self.packets.get(&mut g).len()
    }
}
