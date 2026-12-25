//! Named pipes, and anonymous pipes, which are unnamed instances of the
//! same thing (as on Windows, where CreatePipe makes a named-pipe instance
//! whose read end is the server end and whose write end is the client).
//!
//! A pipe is a name with up to its maximum number of instances. Each
//! instance joins one server end and at most one client end and moves data
//! both ways through two queues: inbound (client to server) and outbound
//! (server to client). An instance is
//!
//! * *listening* from its creation, and again after ConnectNamedPipe
//!   following a disconnect: a client opening the name connects to it (and
//!   completes the ConnectNamedPipe calls waiting there);
//! * *connected*: data flows;
//! * *closing* once one end is closed: the other end reads what is left,
//!   then STATUS_PIPE_BROKEN; its writes fail with STATUS_PIPE_CLOSING;
//! * *disconnected* after DisconnectNamedPipe: queued data is thrown away
//!   and the client end is cut off (STATUS_PIPE_DISCONNECTED) until the
//!   server listens again.
//!
//! A queue holds what was written and not read yet, and reads waiting for
//! data (only while it is empty). A write first feeds waiting reads; the
//! rest is queued. It completes at once if all that is queued then fits in
//! the queue's quota (the buffer size the pipe was created with, 0
//! allowed); otherwise it stays pending, its data already readable, until
//! enough has been read that everything up to its end fits. In a message
//! pipe each write is a message: a read in message mode takes at most one
//! (STATUS_BUFFER_OVERFLOW and the start of it when the buffer is too
//! small, the rest staying for the next read); a read in byte mode, and any
//! read of a byte pipe, takes what is there across writes. A read of 0
//! bytes waits for data and takes none (in message mode it takes an empty
//! message, and reports STATUS_BUFFER_OVERFLOW for any other).
//!
//! Requests that wait (reads, writes beyond the quota, listens) are
//! [`Irp`]s queued in their instance, which completes or cancels them.

use crate::io::{FileIo, Irp, Owner};
use crate::ntstatus::*;
use crate::sched::{WaitQueue, WaitResult};
use crate::sync::SpinLock;
use alloc::collections::VecDeque;
use alloc::string::String;
use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, Ordering};

pub const INSTANCE_NOT_AVAILABLE: NtStatus = 0xC000_00ABu32 as NtStatus;
pub const PIPE_NOT_AVAILABLE: NtStatus = 0xC000_00ACu32 as NtStatus;
pub const INVALID_PIPE_STATE: NtStatus = 0xC000_00ADu32 as NtStatus;
pub const PIPE_BUSY: NtStatus = 0xC000_00AEu32 as NtStatus;
pub const ILLEGAL_FUNCTION: NtStatus = 0xC000_00AFu32 as NtStatus;
pub const PIPE_DISCONNECTED: NtStatus = 0xC000_00B0u32 as NtStatus;
pub const PIPE_CONNECTED: NtStatus = 0xC000_00B2u32 as NtStatus;
pub const PIPE_LISTENING: NtStatus = 0xC000_00B3u32 as NtStatus;
pub const IO_TIMEOUT: NtStatus = 0xC000_00B5u32 as NtStatus;
pub const PIPE_EMPTY: NtStatus = 0xC000_00D9u32 as NtStatus;

/// The buffer size of an anonymous pipe created with size 0.
pub const DEFAULT_SIZE: usize = 4096;
/// Most instances a pipe may be created with (PIPE_UNLIMITED_INSTANCES is
/// passed as u32::MAX).
pub const UNLIMITED: u32 = u32::MAX;

/// FILE_PIPE_*_STATE values.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    Disconnected = 1,
    Listening = 2,
    Connected = 3,
    Closing = 4,
}

/// Which way data flows (NamedPipeConfiguration).
pub const INBOUND: u32 = 0;
pub const OUTBOUND: u32 = 1;
pub const DUPLEX: u32 = 2;

/// A pipe name and its instances.
pub struct Pipe {
    /// Upper-cased, for comparing (pipe names ignore case).
    key: String,
    pub message_type: bool,
    pub config: u32,
    pub max_instances: u32,
    /// WaitNamedPipe's default timeout (100 ns units, negative).
    pub default_timeout: i64,
    instances: SpinLock<Vec<Weak<Instance>>>,
    /// Threads in WaitNamedPipe.
    waiters: WaitQueue,
    /// No instance has an end open any more: the pipe is gone (a thread in
    /// WaitNamedPipe may still hold it). Its name is free for a new pipe,
    /// and its waiters fail with STATUS_OBJECT_NAME_NOT_FOUND, as on
    /// Windows. Set under `instances`.
    gone: AtomicBool,
}

static PIPES: SpinLock<Vec<Weak<Pipe>>> = SpinLock::new(Vec::new());

fn key_of(name: &str) -> Result<String, NtStatus> {
    let mut k = String::new();
    k.try_reserve_exact(name.len()).map_err(|_| INSUFFICIENT_RESOURCES)?;
    for c in name.chars() {
        k.extend(c.to_uppercase());
    }
    Ok(k)
}

fn lookup(key: &str) -> Option<Arc<Pipe>> {
    let mut pipes = PIPES.lock();
    pipes.retain(|p| p.strong_count() > 0);
    pipes.iter().filter_map(Weak::upgrade).find(|p| p.key == key && !p.gone.load(Ordering::Acquire))
}

impl Pipe {
    /// Live instances (those whose server end is open).
    fn live(&self) -> Vec<Arc<Instance>> {
        let mut list = self.instances.lock();
        list.retain(|i| i.strong_count() > 0);
        list.iter().filter_map(Weak::upgrade).filter(|i| i.inner.lock().server_open).collect()
    }

    pub fn current_instances(&self) -> u32 {
        self.live().len() as u32
    }

    fn has_listening(&self) -> bool {
        self.live().iter().any(|i| {
            let g = i.inner.lock();
            g.state == State::Listening && !g.client_open
        })
    }

    /// Called as an end closes: the pipe is gone once none of its
    /// instances has an end open.
    fn end_if_unused(&self) {
        let list = self.instances.lock();
        let used = list.iter().filter_map(Weak::upgrade).any(|i| {
            let g = i.inner.lock();
            g.server_open || g.client_open
        });
        if !used {
            self.gone.store(true, Ordering::Release);
            drop(list);
            self.waiters.wake_all();
        }
    }
}

/// Data written and not yet read: a message, or bytes of a byte pipe.
struct Entry {
    data: Vec<u8>,
    /// Bytes of it already read.
    taken: usize,
    /// A write still pending, and its length.
    write: Option<(Arc<Irp>, usize)>,
}

/// A read waiting for data.
struct Read {
    irp: Arc<Irp>,
    /// In message mode (on a message pipe).
    message: bool,
}

#[derive(Default)]
struct Queue {
    entries: VecDeque<Entry>,
    /// Unread bytes in `entries`.
    bytes: usize,
    reads: VecDeque<Read>,
}

/// A completion to report once the instance's lock is released.
struct Done {
    irp: Arc<Irp>,
    status: NtStatus,
    data: Vec<u8>,
    info: u64,
}

fn run(done: Vec<Done>) {
    for d in done {
        d.irp.complete(d.status, &d.data, d.info);
    }
}

/// The queue the server reads (and the client writes).
const IN: usize = 0;
/// The queue the client reads (and the server writes).
const OUT: usize = 1;

struct Inner {
    state: State,
    server_open: bool,
    client_open: bool,
    /// Counts connections: a client end of an earlier one is cut off.
    generation: u64,
    /// The process that opened the client end last, until the server
    /// disconnects it (0: none).
    client: u64,
    queues: [Queue; 2],
    /// ConnectNamedPipe calls waiting for a client.
    listens: Vec<Arc<Irp>>,
}

/// One instance of a pipe.
pub struct Instance {
    pub pipe: Option<Arc<Pipe>>,
    pub message_type: bool,
    /// Quotas of the inbound and outbound queues.
    quota: [usize; 2],
    /// The process that made the instance (0: the kernel).
    server: u64,
    inner: SpinLock<Inner>,
    me: Weak<Instance>,
}

/// The process that is calling (0: the kernel).
fn caller() -> u64 {
    crate::proc::current_process().map_or(0, |p| p.pid)
}

/// One end of an instance: what a pipe handle refers to.
pub struct End {
    pub instance: Arc<Instance>,
    pub server: bool,
    pub io: FileIo,
    /// The handle's access rights (FILE_READ_DATA, FILE_WRITE_DATA...).
    pub access: u32,
    generation: u64,
    /// Reads in message mode (PIPE_READMODE_MESSAGE).
    pub read_message: AtomicBool,
    /// PIPE_NOWAIT: reads, writes and listens never wait.
    pub nonblocking: AtomicBool,
}

impl Drop for End {
    fn drop(&mut self) {
        self.instance.close(self.server, self.generation);
        if let Some(p) = &self.instance.pipe {
            p.end_if_unused();
        }
    }
}

/// What a request came to.
pub enum Outcome {
    /// A read done at once: its status and data.
    Read(NtStatus, Vec<u8>),
    /// A write done at once: its status and how many bytes went in.
    Wrote(NtStatus, usize),
    /// Failed once taken (reported as a completion, not by the call).
    Failed(NtStatus),
    /// Queued; the instance completes it later.
    Pending,
}

fn bytes(n: usize) -> Result<Vec<u8>, NtStatus> {
    let mut v = Vec::new();
    if v.try_reserve_exact(n).is_err() || !crate::mm::pmm::user_headroom(n.div_ceil(4096) + 1) {
        return Err(INSUFFICIENT_RESOURCES);
    }
    Ok(v)
}

/// Takes the data a read of `len` bytes gets from a queue that has some.
/// Writes whose data is all read complete.
fn take(q: &mut Queue, len: usize, message: bool, done: &mut Vec<Done>) -> Result<(Vec<u8>, NtStatus), NtStatus> {
    let mut out = bytes(len.min(q.bytes))?;
    let mut status = SUCCESS;
    loop {
        let Some(e) = q.entries.front_mut() else { break };
        let left = e.data.len() - e.taken;
        let room = len - out.len();
        let n = left.min(room);
        out.extend_from_slice(&e.data[e.taken..e.taken + n]);
        e.taken += n;
        q.bytes -= n;
        if e.taken == e.data.len() {
            let e = q.entries.pop_front().unwrap();
            if let Some((irp, total)) = e.write {
                done.push(Done { irp, status: SUCCESS, data: Vec::new(), info: total as u64 });
            }
        } else if message {
            status = BUFFER_OVERFLOW;
        }
        if message || out.len() == len {
            break;
        }
    }
    Ok((out, status))
}

/// Completes the pending writes that now fit in the quota.
fn release_writes(q: &mut Queue, quota: usize, done: &mut Vec<Done>) {
    let mut total = 0;
    for e in q.entries.iter_mut() {
        total += e.data.len() - e.taken;
        if total > quota {
            break;
        }
        if let Some((irp, n)) = e.write.take() {
            done.push(Done { irp, status: SUCCESS, data: Vec::new(), info: n as u64 });
        }
    }
}

/// Completes every request waiting in `q` with `status` (reads, and
/// writes whose data is dropped too if `drop_data`).
fn fail_queue(q: &mut Queue, status: NtStatus, drop_data: bool, done: &mut Vec<Done>) {
    for r in q.reads.drain(..) {
        done.push(Done { irp: r.irp, status, data: Vec::new(), info: 0 });
    }
    for e in q.entries.iter_mut() {
        if let Some((irp, _)) = e.write.take() {
            done.push(Done { irp, status, data: Vec::new(), info: 0 });
        }
    }
    if drop_data {
        q.entries.clear();
        q.bytes = 0;
    }
}

impl Instance {
    fn new(pipe: Option<Arc<Pipe>>, message_type: bool, quota: [usize; 2], state: State, client_open: bool) -> Arc<Instance> {
        let server = caller();
        let client = if client_open { server } else { 0 };
        Arc::new_cyclic(|me| Instance {
            pipe,
            message_type,
            quota,
            server,
            inner: SpinLock::new(Inner { state, server_open: true, client_open, generation: 0, client, queues: [Queue::default(), Queue::default()], listens: Vec::new() }),
            me: me.clone(),
        })
    }

    fn owner(&self) -> Weak<dyn Owner> {
        self.me.clone()
    }

    /// The state an end sees (a client end cut off by a disconnect sees
    /// the instance disconnected).
    fn state_for(&self, g: &Inner, server: bool, generation: u64) -> State {
        if !server && generation != g.generation { State::Disconnected } else { g.state }
    }

    /// Bytes waiting to be read by `server`'s end, and the room left in
    /// the queue it writes.
    pub fn quotas_for(&self, server: bool) -> (usize, usize) {
        let g = self.inner.lock();
        let (r, w) = if server { (IN, OUT) } else { (OUT, IN) };
        (g.queues[r].bytes, self.quota[w].saturating_sub(g.queues[w].bytes))
    }

    pub fn quota(&self) -> (usize, usize) {
        (self.quota[IN], self.quota[OUT])
    }

    fn close(&self, server: bool, generation: u64) {
        let mut done = Vec::new();
        {
            let mut g = self.inner.lock();
            if !server && generation != g.generation {
                return; // cut off by a disconnect already
            }
            let connected = g.state == State::Connected;
            let (mine, theirs) = if server { (IN, OUT) } else { (OUT, IN) };
            if server {
                g.server_open = false;
                for irp in core::mem::take(&mut g.listens) {
                    done.push(Done { irp, status: PIPE_BROKEN, data: Vec::new(), info: 0 });
                }
            } else {
                g.client_open = false;
            }
            // This end's reads end. Nobody will read what the other end
            // wrote to it: that is dropped, and writes waiting for room
            // there fail as new ones would.
            for r in g.queues[mine].reads.drain(..) {
                done.push(Done { irp: r.irp, status: PIPE_BROKEN, data: Vec::new(), info: 0 });
            }
            for e in g.queues[mine].entries.drain(..) {
                if let Some((irp, _)) = e.write {
                    done.push(Done { irp, status: PIPE_CLOSING, data: Vec::new(), info: 0 });
                }
            }
            g.queues[mine].bytes = 0;
            // What this end wrote stays readable; its writes are done.
            for e in g.queues[theirs].entries.iter_mut() {
                if let Some((irp, n)) = e.write.take() {
                    done.push(Done { irp, status: SUCCESS, data: Vec::new(), info: n as u64 });
                }
            }
            if connected {
                g.state = State::Closing;
                // The other end's waiting reads find no more data coming.
                for r in g.queues[theirs].reads.drain(..) {
                    done.push(Done { irp: r.irp, status: PIPE_BROKEN, data: Vec::new(), info: 0 });
                }
            }
        }
        run(done);
    }
}

impl Owner for Instance {
    fn withdraw(&self, irp: &Arc<Irp>) -> bool {
        let mut g = self.inner.lock();
        if let Some(i) = g.listens.iter().position(|x| Arc::ptr_eq(x, irp)) {
            g.listens.remove(i);
            return true;
        }
        for q in g.queues.iter_mut() {
            if let Some(i) = q.reads.iter().position(|r| Arc::ptr_eq(&r.irp, irp)) {
                q.reads.remove(i);
                return true;
            }
            if let Some(i) = q.entries.iter().position(|e| e.write.as_ref().is_some_and(|(w, _)| Arc::ptr_eq(w, irp))) {
                // A cancelled write takes back what was not read of it.
                let e = &mut q.entries[i];
                e.write = None;
                if e.taken == 0 {
                    q.bytes -= e.data.len();
                    q.entries.remove(i);
                }
                return true;
            }
        }
        false
    }
}

/// A new instance of pipe `name` (created if it does not exist): returns
/// its server end, and whether the pipe existed.
#[allow(clippy::too_many_arguments)]
pub fn create_server(
    name: &str,
    access: u32,
    synchronous: bool,
    message_type: bool,
    read_message: bool,
    nonblocking: bool,
    config: u32,
    max_instances: u32,
    quota: [usize; 2],
    default_timeout: i64,
    first_only: bool,
) -> Result<(Arc<End>, bool), NtStatus> {
    let (pipe, existed, inst) = loop {
        let key = key_of(name)?;
        let (pipe, existed) = {
            let mut pipes = PIPES.lock();
            pipes.retain(|p| p.strong_count() > 0);
            match pipes.iter().filter_map(Weak::upgrade).find(|p| p.key == key && !p.gone.load(Ordering::Acquire)) {
                Some(p) => {
                    if first_only || p.config != config {
                        return Err(ACCESS_DENIED);
                    }
                    (p, true)
                }
                None => {
                    pipes.try_reserve(1).map_err(|_| INSUFFICIENT_RESOURCES)?;
                    let p = Arc::new(Pipe {
                        key,
                        message_type,
                        config,
                        max_instances,
                        default_timeout,
                        instances: SpinLock::new(Vec::new()),
                        waiters: WaitQueue::new(),
                        gone: AtomicBool::new(false),
                    });
                    pipes.push(Arc::downgrade(&p));
                    (p, false)
                }
            }
        };
        let inst = Instance::new(Some(pipe.clone()), pipe.message_type, quota, State::Listening, false);
        // The count is checked and the instance added under one lock, so
        // two servers creating the last instance at once cannot both get it.
        let mut list = pipe.instances.lock();
        // Its last end closed since it was looked up: a new pipe, then.
        if pipe.gone.load(Ordering::Acquire) {
            continue;
        }
        list.retain(|i| i.strong_count() > 0);
        if pipe.max_instances != UNLIMITED {
            let live = list.iter().filter_map(Weak::upgrade).filter(|i| i.inner.lock().server_open).count();
            if live >= pipe.max_instances as usize {
                return Err(INSTANCE_NOT_AVAILABLE);
            }
        }
        list.try_reserve(1).map_err(|_| INSUFFICIENT_RESOURCES)?;
        list.push(Arc::downgrade(&inst));
        drop(list);
        break (pipe, existed, inst);
    };
    let end = Arc::new(End {
        instance: inst,
        server: true,
        io: FileIo::new(synchronous),
        access,
        generation: 0,
        read_message: AtomicBool::new(read_message && pipe.message_type),
        nonblocking: AtomicBool::new(nonblocking),
    });
    pipe.waiters.wake_all();
    Ok((end, existed))
}

/// Opens pipe `name` as a client: connects to a listening instance.
pub fn open_client(name: &str, access: u32, synchronous: bool) -> Result<Arc<End>, NtStatus> {
    let pipe = lookup(&key_of(name)?).ok_or(OBJECT_NAME_NOT_FOUND)?;
    for inst in pipe.live() {
        let mut g = inst.inner.lock();
        // The server end may have closed since live() looked.
        if g.state != State::Listening || g.client_open || !g.server_open {
            continue;
        }
        g.state = State::Connected;
        g.client_open = true;
        g.client = caller();
        let generation = g.generation;
        let listens = core::mem::take(&mut g.listens);
        drop(g);
        let end = Arc::new(End {
            instance: inst.clone(),
            server: false,
            io: FileIo::new(synchronous),
            access,
            generation,
            read_message: AtomicBool::new(false),
            nonblocking: AtomicBool::new(false),
        });
        for irp in listens {
            irp.complete(SUCCESS, &[], 0);
        }
        return Ok(end);
    }
    Err(PIPE_NOT_AVAILABLE)
}

/// An anonymous pipe with a buffer of `size` bytes (0 = the default):
/// (read end, write end), both for synchronous I/O.
pub fn create_anonymous(size: usize, read_access: u32, write_access: u32) -> (Arc<End>, Arc<End>) {
    let quota = if size == 0 { DEFAULT_SIZE } else { size };
    let inst = Instance::new(None, false, [quota, quota], State::Connected, true);
    let end = |server, access| {
        Arc::new(End {
            instance: inst.clone(),
            server,
            io: FileIo::new(true),
            access,
            generation: 0,
            read_message: AtomicBool::new(false),
            nonblocking: AtomicBool::new(false),
        })
    };
    (end(true, read_access), end(false, write_access))
}

/// WaitNamedPipe: waits until an instance of `name` is listening, for
/// `timeout` (100 ns units, negative; None = the pipe's default). Fails
/// with STATUS_OBJECT_NAME_NOT_FOUND if the pipe goes away meanwhile.
pub fn wait_listening(name: &str, timeout: Option<i64>) -> Result<(), NtStatus> {
    let pipe = lookup(&key_of(name)?).ok_or(OBJECT_NAME_NOT_FOUND)?;
    let t = timeout.unwrap_or(pipe.default_timeout);
    let deadline = if t == i64::MIN { None } else { Some(crate::syscall::deadline_of(t)) };
    let gone = || pipe.gone.load(Ordering::Acquire);
    match pipe.waiters.wait_timeout(|| pipe.has_listening() || gone(), deadline, crate::proc::current_killed) {
        WaitResult::Satisfied if gone() => Err(OBJECT_NAME_NOT_FOUND),
        WaitResult::Satisfied => Ok(()),
        WaitResult::TimedOut => Err(IO_TIMEOUT),
        WaitResult::Interrupted => Err(THREAD_IS_TERMINATING),
    }
}

impl End {
    /// The processes at the client's end (0: none yet) and at the server's.
    pub fn processes(&self) -> (u64, u64) {
        (self.instance.inner.lock().client, self.instance.server)
    }

    fn queues(&self) -> (usize, usize) {
        if self.server { (IN, OUT) } else { (OUT, IN) }
    }

    /// Reads up to `irp.length` bytes.
    pub fn read(&self, irp: &Arc<Irp>) -> Result<Outcome, NtStatus> {
        let inst = &self.instance;
        let len = irp.length;
        let message = inst.message_type && self.read_message.load(Ordering::Relaxed);
        let mut done = Vec::new();
        let outcome = {
            let mut g = inst.inner.lock();
            match inst.state_for(&g, self.server, self.generation) {
                State::Listening => return Err(PIPE_LISTENING),
                State::Disconnected => return Err(PIPE_DISCONNECTED),
                State::Connected | State::Closing => {}
            }
            let (r, _) = self.queues();
            let quota = inst.quota[r];
            let closing = g.state == State::Closing;
            let q = &mut g.queues[r];
            if !q.entries.is_empty() {
                let front_empty = q.entries.front().is_some_and(|e| e.taken == e.data.len());
                if len == 0 && !(message && front_empty) {
                    // A read of nothing: in message mode it reports the
                    // message it does not take.
                    Outcome::Read(if message { BUFFER_OVERFLOW } else { SUCCESS }, Vec::new())
                } else {
                    let (data, status) = take(q, len, message, &mut done)?;
                    release_writes(q, quota, &mut done);
                    Outcome::Read(status, data)
                }
            } else if closing {
                return Err(PIPE_BROKEN);
            } else if self.nonblocking.load(Ordering::Relaxed) {
                return Err(PIPE_EMPTY);
            } else {
                q.reads.try_reserve(1).map_err(|_| INSUFFICIENT_RESOURCES)?;
                q.reads.push_back(Read { irp: irp.clone(), message });
                irp.set_owner(inst.owner());
                Outcome::Pending
            }
        };
        run(done);
        Ok(outcome)
    }

    /// Writes `data` (a message, in a message pipe).
    pub fn write(&self, irp: &Arc<Irp>, data: Vec<u8>) -> Result<Outcome, NtStatus> {
        let inst = &self.instance;
        let len = data.len();
        let mut done = Vec::new();
        let outcome = {
            let mut g = inst.inner.lock();
            match inst.state_for(&g, self.server, self.generation) {
                State::Listening => return Err(PIPE_LISTENING),
                State::Disconnected => return Err(PIPE_DISCONNECTED),
                State::Closing => return Err(PIPE_CLOSING),
                State::Connected => {}
            }
            if len == 0 && !inst.message_type {
                return Ok(Outcome::Wrote(SUCCESS, 0));
            }
            let (_, w) = self.queues();
            let quota = inst.quota[w];
            let q = &mut g.queues[w];
            let mut at = 0;
            let mut delivered = false;
            if q.entries.is_empty() {
                // Waiting reads get the data first.
                while let Some(r) = q.reads.front() {
                    let want = r.irp.length;
                    let message = r.message;
                    if inst.message_type && message {
                        let n = want.min(len - at);
                        let full = n == len - at;
                        let mut part = bytes(n)?;
                        part.extend_from_slice(&data[at..at + n]);
                        let r = q.reads.pop_front().unwrap();
                        done.push(Done { irp: r.irp, status: if full { SUCCESS } else { BUFFER_OVERFLOW }, data: part, info: n as u64 });
                        at += n;
                        if full {
                            delivered = true;
                            break;
                        }
                    } else {
                        let n = want.min(len - at);
                        let mut part = bytes(n)?;
                        part.extend_from_slice(&data[at..at + n]);
                        let r = q.reads.pop_front().unwrap();
                        done.push(Done { irp: r.irp, status: SUCCESS, data: part, info: n as u64 });
                        at += n;
                        if at == len {
                            delivered = true;
                            break;
                        }
                    }
                }
            }
            if delivered {
                Outcome::Wrote(SUCCESS, len)
            } else {
                let rest = len - at;
                if at == 0 && self.nonblocking.load(Ordering::Relaxed) && q.bytes + rest > quota {
                    // PIPE_NOWAIT: a message that does not fit is not
                    // written; of bytes, what fits is.
                    let fits = if inst.message_type { 0 } else { quota.saturating_sub(q.bytes) };
                    if fits > 0 {
                        let mut part = bytes(fits)?;
                        part.extend_from_slice(&data[..fits]);
                        q.entries.try_reserve(1).map_err(|_| INSUFFICIENT_RESOURCES)?;
                        q.entries.push_back(Entry { data: part, taken: 0, write: None });
                        q.bytes += fits;
                    }
                    Outcome::Wrote(SUCCESS, fits)
                } else {
                    q.entries.try_reserve(1).map_err(|_| INSUFFICIENT_RESOURCES)?;
                    q.bytes += rest;
                    let pending = q.bytes > quota && !self.nonblocking.load(Ordering::Relaxed);
                    if pending {
                        irp.set_owner(inst.owner());
                    }
                    q.entries.push_back(Entry { data, taken: at, write: pending.then(|| (irp.clone(), len)) });
                    if pending { Outcome::Pending } else { Outcome::Wrote(SUCCESS, len) }
                }
            }
        };
        run(done);
        Ok(outcome)
    }

    /// FSCTL_PIPE_PEEK: (state, bytes available, messages, length of the
    /// message, the first `max` bytes of it or of the data).
    pub fn peek(&self, max: usize) -> Result<(State, usize, usize, usize, Vec<u8>), NtStatus> {
        let inst = &self.instance;
        let g = inst.inner.lock();
        let state = inst.state_for(&g, self.server, self.generation);
        if !self.server && state == State::Disconnected {
            return Err(PIPE_DISCONNECTED);
        }
        if matches!(state, State::Disconnected | State::Listening) {
            return Err(INVALID_PIPE_STATE);
        }
        let (r, _) = self.queues();
        let q = &g.queues[r];
        if q.entries.is_empty() && state == State::Closing {
            return Err(PIPE_BROKEN);
        }
        let mut out = bytes(max.min(q.bytes))?;
        let (messages, length) = if inst.message_type {
            match q.entries.front() {
                Some(e) => {
                    let rest = &e.data[e.taken..];
                    out.extend_from_slice(&rest[..rest.len().min(max)]);
                    (q.entries.len(), rest.len())
                }
                None => (0, 0),
            }
        } else {
            for e in &q.entries {
                let rest = &e.data[e.taken..];
                let n = rest.len().min(max - out.len());
                out.extend_from_slice(&rest[..n]);
                if out.len() == max {
                    break;
                }
            }
            (0, 0)
        };
        Ok((state, q.bytes, messages, length, out))
    }

    /// FSCTL_PIPE_LISTEN (ConnectNamedPipe).
    pub fn listen(&self, irp: &Arc<Irp>) -> Result<Outcome, NtStatus> {
        if !self.server {
            return Err(ILLEGAL_FUNCTION);
        }
        let inst = &self.instance;
        let woke = {
            let mut g = inst.inner.lock();
            let was = g.state;
            match was {
                State::Connected => return Err(PIPE_CONNECTED),
                State::Closing => return Err(PIPE_CLOSING),
                State::Disconnected => g.state = State::Listening,
                State::Listening => {}
            }
            if self.nonblocking.load(Ordering::Relaxed) {
                drop(g);
                if was == State::Disconnected {
                    self.wake_waiters();
                }
                return Err(PIPE_LISTENING);
            }
            g.listens.try_reserve(1).map_err(|_| INSUFFICIENT_RESOURCES)?;
            g.listens.push(irp.clone());
            irp.set_owner(inst.owner());
            was == State::Disconnected
        };
        if woke {
            self.wake_waiters();
        }
        Ok(Outcome::Pending)
    }

    fn wake_waiters(&self) {
        if let Some(p) = &self.instance.pipe {
            p.waiters.wake_all();
        }
    }

    /// FSCTL_PIPE_DISCONNECT (DisconnectNamedPipe).
    pub fn disconnect(&self) -> Result<(), NtStatus> {
        if !self.server {
            return Err(if self.state() == State::Disconnected { PIPE_DISCONNECTED } else { ILLEGAL_FUNCTION });
        }
        let mut done = Vec::new();
        {
            let mut g = self.instance.inner.lock();
            match g.state {
                State::Disconnected => return Err(PIPE_DISCONNECTED),
                State::Listening => {
                    for irp in core::mem::take(&mut g.listens) {
                        done.push(Done { irp, status: PIPE_DISCONNECTED, data: Vec::new(), info: 0 });
                    }
                }
                State::Connected | State::Closing => {
                    for q in g.queues.iter_mut() {
                        fail_queue(q, PIPE_DISCONNECTED, true, &mut done);
                    }
                    g.client_open = false;
                    g.client = 0;
                    g.generation += 1;
                }
            }
            g.state = State::Disconnected;
        }
        run(done);
        Ok(())
    }

    /// FSCTL_PIPE_TRANSCEIVE (TransactNamedPipe): writes `data` as a
    /// message and reads the reply into `irp`'s buffer.
    pub fn transceive(&self, irp: &Arc<Irp>, data: Vec<u8>) -> Result<Outcome, NtStatus> {
        let inst = &self.instance;
        if !inst.message_type || !self.read_message.load(Ordering::Relaxed) {
            return Ok(Outcome::Failed(INVALID_PIPE_STATE));
        }
        {
            let g = inst.inner.lock();
            let (r, _) = self.queues();
            if !g.queues[r].entries.is_empty() {
                return Ok(Outcome::Failed(PIPE_BUSY));
            }
        }
        // The request goes in whatever the quota (as NPFS does for
        // transactions); then the reply is read.
        let mut done = Vec::new();
        {
            let mut g = inst.inner.lock();
            match inst.state_for(&g, self.server, self.generation) {
                State::Listening => return Err(PIPE_LISTENING),
                State::Disconnected => return Err(PIPE_DISCONNECTED),
                State::Closing => return Err(PIPE_CLOSING),
                State::Connected => {}
            }
            let (_, w) = self.queues();
            let q = &mut g.queues[w];
            let len = data.len();
            if q.entries.is_empty() && !q.reads.is_empty() {
                let r = q.reads.pop_front().unwrap();
                let n = r.irp.length.min(len);
                let full = n == len || !r.message;
                let mut part = bytes(n)?;
                part.extend_from_slice(&data[..n]);
                done.push(Done { irp: r.irp, status: if full { SUCCESS } else { BUFFER_OVERFLOW }, data: part, info: n as u64 });
                if n < len {
                    q.entries.try_reserve(1).map_err(|_| INSUFFICIENT_RESOURCES)?;
                    q.bytes += len - n;
                    q.entries.push_back(Entry { data, taken: n, write: None });
                }
            } else {
                q.entries.try_reserve(1).map_err(|_| INSUFFICIENT_RESOURCES)?;
                q.bytes += len;
                q.entries.push_back(Entry { data, taken: 0, write: None });
            }
        }
        run(done);
        self.read(irp)
    }

    /// The state of the instance as this end sees it.
    pub fn state(&self) -> State {
        let g = self.instance.inner.lock();
        self.instance.state_for(&g, self.server, self.generation)
    }
}

/// True if `name` (an NT path) is in the named-pipe file system; returns
/// the pipe's name (empty for the root).
pub fn pipe_name(name: &str) -> Option<&str> {
    for pre in ["\\??\\pipe\\", "\\Device\\NamedPipe\\", "\\DosDevices\\pipe\\", "\\GLOBAL??\\pipe\\"] {
        if let Some(head) = name.get(..pre.len()) {
            if head.eq_ignore_ascii_case(pre) {
                return Some(&name[pre.len()..]);
            }
        }
    }
    None
}
