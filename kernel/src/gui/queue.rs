//! Message queues: one for each thread that uses the window manager,
//! made the first time the thread needs one.
//!
//! A queue holds the messages posted to the thread (in order), the
//! messages other threads sent to it and that it has not taken yet, the
//! answers to its SendMessageCallback calls, its quit flag and its timers.
//! Its state lives under the dispatcher lock, so that a change and the
//! wake-up of a thread waiting for it are one step, and a queue is itself
//! a waitable object (`Waitable::Queue`) whose signal state says whether
//! what its thread waits for is there; only that thread waits for it.
//!
//! Windows's rules, measured with small programs on Windows 11:
//!
//! * A message sent from another thread is handled only when the
//!   receiving thread looks at its queue: inside GetMessage, PeekMessage
//!   (whatever their filters) and while it waits in SendMessage itself.
//!   MsgWaitForMultipleObjects and WaitMessage only return; nothing else
//!   handles them. Sent messages come before posted ones.
//! * WM_QUIT (PostQuitMessage's flag) comes once no posted message is
//!   left, whatever the filter asks for; then timers (WM_TIMER is made when
//!   it is asked for, so at most one is ever pending per timer). Timers due
//!   at the same time come newest first.
//! * Input is "new" until the thread looks at its queue: GetMessage and
//!   PeekMessage make everything old (even when they find nothing);
//!   GetQueueStatus has new bits of its own that only it and those two
//!   clear. MsgWaitForMultipleObjects waits for new input of its mask
//!   (MWMO_INPUTAVAILABLE: any input), and looks at input before handles.
//! * SendMessageTimeout gives up after its timeout: a message not taken
//!   yet is taken back; one being handled is answered into the void.
//! * When a thread ends, the messages sent to it are answered with 0.

use crate::ntstatus::*;
use crate::proc::dispatcher::{self, DCell, Guard, Header, Waitable};
use crate::sync::SpinLock;
use alloc::collections::{BTreeMap, VecDeque};
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use opos_winabi::user as abi;

pub const WM_QUIT: u32 = 0x0012;
pub const WM_TIMER: u32 = 0x0113;
pub const WM_PAINT: u32 = 0x000F;

/// Internal wake bit: the answer the thread waits for in SendMessage came.
const QS_REPLY: u32 = 0x8000_0000;
/// What GetMessage and PeekMessage look at.
const QS_ANY: u32 = abi::QS_POSTMESSAGE | abi::QS_ALLPOSTMESSAGE | abi::QS_TIMER | abi::QS_SENDMESSAGE | abi::QS_PAINT;
/// Most messages a queue holds (Windows's default USERPostMessageLimit).
pub const POST_LIMIT: usize = 10_000;
/// SetTimer's limits (USER_TIMER_MINIMUM, USER_TIMER_MAXIMUM).
pub const TIMER_MIN_MS: u64 = 10;
pub const TIMER_MAX_MS: u64 = 0x7FFF_FFFF;
/// A thread that has not looked at its queue for this long while
/// messages wait counts as hung (SMTO_ABORTIFHUNG).
const HUNG_MS: u64 = 5000;

/// A posted message.
#[derive(Clone, Copy)]
struct Posted {
    hwnd: u32,
    msg: u32,
    wparam: u64,
    lparam: u64,
    time: u32,
}

/// How a sent message is answered.
#[derive(Clone)]
pub enum SentKind {
    /// SendMessage(Timeout): the sender waits.
    Send,
    /// SendNotifyMessage: nobody waits.
    Notify,
    /// SendMessageCallback: the answer goes to the sender's queue.
    Callback { proc: u64, data: u64 },
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// In the receiver's queue.
    Queued,
    /// Being handled.
    Taken,
    Answered,
    /// The sender gave up.
    Abandoned,
}

struct SentState {
    phase: Phase,
    result: i64,
    reply: Vec<u8>,
}

/// A message sent from one thread to another's window.
pub struct Sent {
    pub hwnd: u32,
    pub msg: u32,
    pub wparam: u64,
    pub lparam: u64,
    pub kind: SentKind,
    /// The message's text is ANSI.
    pub ansi: bool,
    /// The data its pointer named, when the sender is another process.
    pub data: Option<Vec<u8>>,
    /// The sending thread's queue (also for notifications: InSendMessage
    /// says who sent it).
    pub sender: Arc<Queue>,
    target: Arc<Queue>,
    st: DCell<SentState>,
}

impl Sent {
    pub fn new(hwnd: u32, msg: u32, wparam: u64, lparam: u64, kind: SentKind, ansi: bool, data: Option<Vec<u8>>, sender: Arc<Queue>, target: Arc<Queue>) -> Arc<Self> {
        Arc::new(Self { hwnd, msg, wparam, lparam, kind, ansi, data, sender, target, st: DCell::new(SentState { phase: Phase::Queued, result: 0, reply: Vec::new() }) })
    }

    /// The ISMEX_* flags of the message.
    fn ismex(&self, g: &mut Guard) -> u32 {
        let kind = match self.kind {
            SentKind::Send => abi::ISMEX_SEND,
            SentKind::Notify => abi::ISMEX_NOTIFY,
            SentKind::Callback { .. } => abi::ISMEX_CALLBACK,
        };
        let replied = !matches!(self.st.get(g).phase, Phase::Taken | Phase::Queued);
        kind | if replied { abi::ISMEX_REPLIED } else { 0 }
    }
}

/// The answer to a SendMessageCallback, for the sender's queue.
#[derive(Clone, Copy)]
pub struct Callback {
    pub hwnd: u32,
    pub msg: u32,
    pub proc: u64,
    pub data: u64,
    pub result: i64,
}

/// A message this thread sent and waits for.
struct Outgoing {
    sent: Arc<Sent>,
    deadline: Option<u64>,
    block: bool,
}

struct Timer {
    /// 0 for a thread timer.
    hwnd: u32,
    id: u64,
    /// Interval in TSC ticks.
    period: u64,
    due: u64,
    proc: u64,
    /// Its being due was reported as new input.
    announced: bool,
}

struct State {
    posted: VecDeque<Posted>,
    sent: VecDeque<Arc<Sent>>,
    callbacks: VecDeque<Callback>,
    /// Sent messages the thread is handling, innermost last.
    receiving: Vec<Arc<Sent>>,
    /// Messages the thread sent and waits for, innermost last.
    outgoing: Vec<Outgoing>,
    quit: Option<i32>,
    /// Newest first.
    timers: Vec<Timer>,
    /// QS bits that came since the thread last looked (for waits), and
    /// GetQueueStatus's own.
    new_wait: u32,
    new_status: u32,
    /// What the thread's current wait is for, and whether only new input
    /// counts.
    mask: u32,
    mask_new: bool,
    last_time: u32,
    last_look: u64,
    /// One of the messages the thread sent was answered since its
    /// SendMessage last looked.
    answered: bool,
    /// The thread's windows that need WM_PAINT ([`paint_need`]).
    paints: u32,
}

pub struct Queue {
    pub tid: u64,
    pub pid: u64,
    pub header: DCell<Header>,
    st: DCell<State>,
    alive: AtomicBool,
}

/// Queues by thread id.
static QUEUES: SpinLock<BTreeMap<u64, Arc<Queue>>> = SpinLock::new(BTreeMap::new());

fn now() -> u64 {
    crate::arch::cpu::rdtsc()
}

/// Milliseconds since boot (GetTickCount's clock; at most 1 ms behind it,
/// never ahead).
pub fn ms_now() -> u32 {
    crate::time::ticks_to_ms_fast(now()) as u32
}

fn ms_to_ticks(ms: u64) -> u64 {
    crate::time::us_to_ticks(ms.saturating_mul(1000))
}

/// The queue of the running user thread, made if it has none.
pub fn current() -> Result<Arc<Queue>, NtStatus> {
    crate::sched::with_current(|t| {
        let u = t.user.as_ref().ok_or(INVALID_PARAMETER)?;
        if let Some(q) = u.queue.get() {
            return Ok(q.clone());
        }
        let q = u.queue.get_or_set(|| new_queue(t.id, u.process.pid));
        QUEUES.lock().insert(q.tid, q.clone());
        Ok(q.clone())
    })
}

fn new_queue(tid: u64, pid: u64) -> Arc<Queue> {
    Arc::new(Queue {
        tid,
        pid,
        header: DCell::new(Header::new(0)),
        st: DCell::new(State {
            posted: VecDeque::new(),
            sent: VecDeque::new(),
            callbacks: VecDeque::new(),
            receiving: Vec::new(),
            outgoing: Vec::new(),
            quit: None,
            timers: Vec::new(),
            new_wait: 0,
            new_status: 0,
            mask: 0,
            mask_new: false,
            last_time: 0,
            last_look: now(),
            answered: false,
            paints: 0,
        }),
        alive: AtomicBool::new(true),
    })
}

/// The queue of the running thread if it has one.
pub fn current_if_any() -> Option<Arc<Queue>> {
    crate::sched::with_current(|t| t.user.as_ref()?.queue.get().cloned())
}

/// The queue of thread `tid`, if it has one.
pub fn of_thread(tid: u64) -> Option<Arc<Queue>> {
    QUEUES.lock().get(&tid).cloned()
}

impl State {
    /// The kinds of input there are now.
    fn bits(&self, t: u64) -> u32 {
        let mut b = 0;
        if !self.posted.is_empty() || self.quit.is_some() {
            b |= abi::QS_POSTMESSAGE | abi::QS_ALLPOSTMESSAGE;
        }
        if !self.sent.is_empty() || !self.callbacks.is_empty() {
            b |= abi::QS_SENDMESSAGE;
        }
        if self.timers.iter().any(|x| x.due <= t) {
            b |= abi::QS_TIMER;
        }
        if self.answered {
            b |= QS_REPLY;
        }
        if self.paints > 0 {
            b |= abi::QS_PAINT;
        }
        b
    }

    /// Reports timers that became due as new input.
    fn refresh(&mut self, t: u64) {
        for x in &mut self.timers {
            if x.due <= t && !x.announced {
                x.announced = true;
                self.new_wait |= abi::QS_TIMER;
                self.new_status |= abi::QS_TIMER;
            }
        }
    }

    /// The earliest time a timer not yet reported becomes due.
    fn next_due(&self) -> Option<u64> {
        self.timers.iter().filter(|x| !x.announced).map(|x| x.due).min()
    }

    fn arrived(&mut self, bits: u32) {
        self.new_wait |= bits;
        self.new_status |= bits;
    }
}

/// Recomputes `q`'s signal state for its thread's current wait and wakes
/// the thread if it is satisfied.
fn update(g: &mut Guard, q: &Arc<Queue>) {
    let st = q.st.get(g);
    let cur = st.bits(now());
    let have = if st.mask_new { st.new_wait | (cur & QS_REPLY) } else { cur };
    let signaled = have & st.mask != 0;
    q.header.get(g).signal = i32::from(signaled);
    if signaled {
        dispatcher::wake_waiters(g, &Waitable::Queue(q.clone()));
    }
}

/// Waits for `q`'s state to match `mask` (new input only if `new`), at
/// most until `deadline`. The lock is released while waiting.
fn wait(mut g: Guard, q: &Arc<Queue>, mask: u32, new: bool, deadline: Option<u64>) -> Result<NtStatus, NtStatus> {
    {
        let st = q.st.get(&mut g);
        st.mask = mask;
        st.mask_new = new;
    }
    update(&mut g, q);
    let r = dispatcher::wait_locked(g, &[Waitable::Queue(q.clone())], false, deadline, false, crate::proc::current_killed);
    let mut g = dispatcher::lock();
    q.st.get(&mut g).mask = 0;
    q.header.get(&mut g).signal = 0;
    r
}

// ------------------------------------------------------------ posting ----

/// Posts a message to `q` (PostMessage, PostThreadMessage).
pub fn post(q: &Arc<Queue>, hwnd: u32, msg: u32, wparam: u64, lparam: u64) -> Result<(), NtStatus> {
    let mut g = dispatcher::lock();
    if !q.alive.load(Ordering::Acquire) {
        return Err(abi::win32_error(1444)); // ERROR_INVALID_THREAD_ID
    }
    let st = q.st.get(&mut g);
    if st.posted.len() >= POST_LIMIT {
        return Err(abi::win32_error(1816)); // ERROR_NOT_ENOUGH_QUOTA
    }
    st.posted.try_reserve(1).map_err(|_| NO_MEMORY)?;
    st.posted.push_back(Posted { hwnd, msg, wparam, lparam, time: ms_now() });
    st.arrived(abi::QS_POSTMESSAGE | abi::QS_ALLPOSTMESSAGE);
    update(&mut g, q);
    Ok(())
}

/// PostQuitMessage: sets the quit flag with `code` (the last call wins).
pub fn post_quit(q: &Arc<Queue>, code: i32) {
    let mut g = dispatcher::lock();
    let st = q.st.get(&mut g);
    st.quit = Some(code);
    st.arrived(abi::QS_POSTMESSAGE | abi::QS_ALLPOSTMESSAGE);
    update(&mut g, q);
}

/// Drops what `q` holds for window `hwnd`, which is being freed: its
/// posted messages and timers.
pub fn forget_window(q: &Arc<Queue>, hwnd: u32) {
    let mut g = dispatcher::lock();
    let st = q.st.get(&mut g);
    st.posted.retain(|m| m.hwnd != hwnd);
    st.timers.retain(|t| t.hwnd != hwnd);
}

/// One more (`more`) or one fewer of `q`'s thread's windows needs
/// WM_PAINT. Called with the window manager's lock held.
pub fn paint_need(q: &Arc<Queue>, more: bool) {
    let mut g = dispatcher::lock();
    let st = q.st.get(&mut g);
    if more {
        st.paints += 1;
        if st.paints == 1 {
            st.arrived(abi::QS_PAINT);
        }
    } else {
        st.paints = st.paints.saturating_sub(1);
    }
    update(&mut g, q);
}

// ------------------------------------------------------------ timers ----

static NEXT_TIMER_ID: AtomicU64 = AtomicU64::new(0x7FFF);

/// SetTimer on `q` (the thread of window `hwnd`, or the caller for a
/// thread timer, `hwnd` 0): a timer with the same window and id is
/// replaced. Returns the timer's id (thread timers get one of their own
/// unless `id` names one of the thread's).
pub fn set_timer(q: &Arc<Queue>, hwnd: u32, id: u64, elapse_ms: u64, proc: u64) -> Result<u64, NtStatus> {
    let period = ms_to_ticks(elapse_ms.clamp(TIMER_MIN_MS, TIMER_MAX_MS));
    let mut g = dispatcher::lock();
    let st = q.st.get(&mut g);
    let t = now();
    if let Some(x) = st.timers.iter_mut().find(|x| x.hwnd == hwnd && x.id == id && (hwnd != 0 || id != 0)) {
        x.period = period;
        x.due = t + period;
        x.proc = proc;
        x.announced = false;
        return Ok(id);
    }
    let id = if hwnd != 0 {
        id
    } else {
        loop {
            let n = NEXT_TIMER_ID.fetch_sub(1, Ordering::Relaxed);
            let n = 0x100 + n % 0x7F00;
            if !st.timers.iter().any(|x| x.hwnd == 0 && x.id == n) {
                break n;
            }
        }
    };
    st.timers.try_reserve(1).map_err(|_| NO_MEMORY)?;
    st.timers.insert(0, Timer { hwnd, id, period, due: t + period, proc, announced: false });
    Ok(id)
}

/// KillTimer: false if there is no such timer.
pub fn kill_timer(q: &Arc<Queue>, hwnd: u32, id: u64) -> bool {
    let mut g = dispatcher::lock();
    let st = q.st.get(&mut g);
    let before = st.timers.len();
    st.timers.retain(|x| !(x.hwnd == hwnd && x.id == id));
    st.timers.len() != before
}

// --------------------------------------------------- looking (peek) ----

/// Which messages GetMessage/PeekMessage want.
pub struct Filter {
    /// None: any window and thread messages; Some(empty): thread messages
    /// only (hwnd -1); else these windows (the one asked for and its
    /// descendants).
    pub hwnds: Option<Vec<u32>>,
    pub min: u32,
    pub max: u32,
    /// QS_* kinds to look at (PM_QS_*), 0 for all.
    pub kinds: u32,
    /// Whether to report that a window needs WM_PAINT ([`Got::Paint`]).
    pub paint: bool,
}

impl Filter {
    fn hwnd_ok(&self, h: u32) -> bool {
        match &self.hwnds {
            None => true,
            Some(v) if v.is_empty() => h == 0,
            Some(v) => v.contains(&h),
        }
    }

    fn msg_ok(&self, m: u32) -> bool {
        if self.min == 0 && self.max == 0 {
            true
        } else if self.min <= self.max {
            (self.min..=self.max).contains(&m)
        } else {
            m >= self.min || m <= self.max
        }
    }

    fn kind(&self, qs: u32) -> bool {
        self.kinds == 0 || self.kinds & qs != 0
    }
}

/// What looking at the queue found.
pub enum Got {
    None,
    Posted(abi::Message),
    Sent(Arc<Sent>),
    Callback(Callback),
    /// A sent message whose data needs a buffer of this many bytes.
    TooSmall(usize),
    /// One of the thread's windows needs WM_PAINT (the caller finds
    /// which, under the window manager's lock).
    Paint,
}

/// GetMessage, PeekMessage and WaitMessage on the caller's queue `q`:
/// hands over the first answer to a callback, sent message, matching
/// posted message, WM_QUIT or due timer, in that order (a sent message
/// is taken: the caller must answer it with [`reply`]). With `wait`, waits
/// until there is one; with `wait_only` (WaitMessage) returns once there
/// is new input instead, without taking anything.
pub fn peek(q: &Arc<Queue>, f: &Filter, remove: bool, wait_for: bool, wait_only: bool, data_cap: usize) -> Result<Got, NtStatus> {
    loop {
        let mut g = dispatcher::lock();
        let t = now();
        let st = q.st.get(&mut g);
        st.refresh(t);
        if wait_only {
            if st.new_wait & (abi::QS_VALID | QS_ANY) != 0 {
                return Ok(Got::None);
            }
            let deadline = st.next_due();
            if wait(g, q, abi::QS_VALID, true, deadline)? == THREAD_IS_TERMINATING {
                return Err(THREAD_IS_TERMINATING);
            }
            continue;
        }
        st.new_wait = 0;
        st.new_status = 0;
        st.last_look = t;
        if f.kind(abi::QS_SENDMESSAGE) {
            if let Some(cb) = st.callbacks.pop_front() {
                return Ok(Got::Callback(cb));
            }
            if let Some(s) = st.sent.front() {
                let need = s.data.as_ref().map_or(0, Vec::len);
                if need > data_cap {
                    return Ok(Got::TooSmall(need));
                }
                let s = st.sent.pop_front().unwrap();
                st.receiving.try_reserve(1).map_err(|_| NO_MEMORY)?;
                st.receiving.push(s.clone());
                s.st.get(&mut g).phase = Phase::Taken;
                return Ok(Got::Sent(s));
            }
        }
        let st = q.st.get(&mut g);
        if f.kind(abi::QS_POSTMESSAGE) {
            if let Some(i) = st.posted.iter().position(|m| f.hwnd_ok(m.hwnd) && f.msg_ok(m.msg)) {
                let m = if remove { st.posted.remove(i).unwrap() } else { st.posted[i] };
                if remove {
                    st.last_time = m.time;
                }
                return Ok(Got::Posted(abi::Message { hwnd: u64::from(m.hwnd), message: m.msg, time: m.time, wparam: m.wparam, lparam: m.lparam, pt_x: 0, pt_y: 0 }));
            }
            if st.posted.is_empty() {
                if let Some(code) = st.quit {
                    if remove {
                        st.quit = None;
                    }
                    let time = ms_now();
                    if remove {
                        st.last_time = time;
                    }
                    return Ok(Got::Posted(abi::Message { hwnd: 0, message: WM_QUIT, time, wparam: code as u32 as u64, lparam: 0, pt_x: 0, pt_y: 0 }));
                }
            }
        }
        if f.paint && st.paints > 0 && f.kind(abi::QS_PAINT) && f.msg_ok(WM_PAINT) && f.hwnds.as_ref().is_none_or(|v| !v.is_empty()) {
            return Ok(Got::Paint);
        }
        if f.kind(abi::QS_TIMER) && f.msg_ok(WM_TIMER) {
            if let Some(x) = st.timers.iter_mut().find(|x| x.due <= t && f.hwnd_ok(x.hwnd)) {
                let m = abi::Message { hwnd: u64::from(x.hwnd), message: WM_TIMER, time: ms_now(), wparam: x.id, lparam: x.proc, pt_x: 0, pt_y: 0 };
                if remove {
                    x.due = t + x.period;
                    x.announced = false;
                    st.last_time = m.time;
                }
                return Ok(Got::Posted(m));
            }
        }
        if !wait_for {
            return Ok(Got::None);
        }
        let deadline = st.next_due();
        if wait(g, q, QS_ANY, true, deadline)? == THREAD_IS_TERMINATING {
            return Err(THREAD_IS_TERMINATING);
        }
    }
}

// ----------------------------------------------------------- sending ----

/// How a SendMessage to another thread ended (or paused).
pub enum Sending {
    /// Answered with this result (and the receiver's data for the
    /// sender's memory, from another process).
    Done(i64, Vec<u8>),
    /// A message sent to the waiting thread, which it must handle (and
    /// answer) before it goes on waiting.
    Incoming(Arc<Sent>),
    /// A sent message whose data needs a buffer this large.
    TooSmall(usize),
    Timeout,
}

/// Whether the thread of `q` seems hung: messages have waited for it
/// longer than Windows's 5 seconds.
pub fn hung(q: &Arc<Queue>) -> bool {
    let mut g = dispatcher::lock();
    let t = now();
    let st = q.st.get(&mut g);
    let waiting = !st.posted.is_empty() || !st.sent.is_empty();
    waiting && t.saturating_sub(st.last_look) > ms_to_ticks(HUNG_MS)
}

/// Queues `s` for its receiver and, for SendMessage, waits for the answer
/// (see [`send_wait`]); notifications and callback sends return at once
/// (with result 1).
pub fn send(me: &Arc<Queue>, s: Arc<Sent>, deadline: Option<u64>, block: bool, data_cap: usize) -> Result<Sending, NtStatus> {
    {
        let mut g = dispatcher::lock();
        let target = s.target.clone();
        if !target.alive.load(Ordering::Acquire) {
            return Err(abi::win32_error(1400)); // ERROR_INVALID_WINDOW_HANDLE
        }
        let st = target.st.get(&mut g);
        st.sent.try_reserve(1).map_err(|_| NO_MEMORY)?;
        st.sent.push_back(s.clone());
        st.arrived(abi::QS_SENDMESSAGE);
        update(&mut g, &target);
        if !matches!(s.kind, SentKind::Send) {
            return Ok(Sending::Done(1, Vec::new()));
        }
        let mine = me.st.get(&mut g);
        mine.outgoing.try_reserve(1).map_err(|_| NO_MEMORY)?;
        mine.outgoing.push(Outgoing { sent: s, deadline, block });
    }
    send_wait(me, data_cap)
}

/// Waits for the answer to the last message the thread sent, handing over
/// messages sent to it meanwhile (unless SMTO_BLOCK).
pub fn send_wait(me: &Arc<Queue>, data_cap: usize) -> Result<Sending, NtStatus> {
    loop {
        let mut g = dispatcher::lock();
        let t = now();
        let st = me.st.get(&mut g);
        st.answered = false;
        let Some(out) = st.outgoing.last() else { return Err(INVALID_PARAMETER) };
        let (sent, deadline, block) = (out.sent.clone(), out.deadline, out.block);
        let phase = sent.st.get(&mut g).phase;
        if phase == Phase::Answered {
            let r = sent.st.get(&mut g);
            let (result, reply) = (r.result, core::mem::take(&mut r.reply));
            me.st.get(&mut g).outgoing.pop();
            return Ok(Sending::Done(result, reply));
        }
        let st = me.st.get(&mut g);
        if !block && let Some(s) = st.sent.front() {
            let need = s.data.as_ref().map_or(0, Vec::len);
            if need > data_cap {
                return Ok(Sending::TooSmall(need));
            }
            let s = st.sent.pop_front().unwrap();
            st.receiving.try_reserve(1).map_err(|_| NO_MEMORY)?;
            st.receiving.push(s.clone());
            s.st.get(&mut g).phase = Phase::Taken;
            return Ok(Sending::Incoming(s));
        }
        if deadline.is_some_and(|d| t >= d) {
            abandon(&mut g, &sent);
            me.st.get(&mut g).outgoing.pop();
            return Ok(Sending::Timeout);
        }
        let mask = QS_REPLY | if block { 0 } else { abi::QS_SENDMESSAGE };
        if wait(g, me, mask, false, deadline)? == THREAD_IS_TERMINATING {
            let mut g = dispatcher::lock();
            abandon(&mut g, &sent);
            me.st.get(&mut g).outgoing.pop();
            return Err(THREAD_IS_TERMINATING);
        }
    }
}

/// The sender of `s` gives up: a message not taken yet leaves the
/// receiver's queue; an answer still to come is dropped.
fn abandon(g: &mut Guard, s: &Arc<Sent>) {
    let phase = s.st.get(g).phase;
    match phase {
        Phase::Queued => {
            s.target.st.get(g).sent.retain(|x| !Arc::ptr_eq(x, s));
            s.st.get(g).phase = Phase::Abandoned;
        }
        Phase::Taken => s.st.get(g).phase = Phase::Abandoned,
        Phase::Answered | Phase::Abandoned => {}
    }
}

/// Gives `s` its answer and tells whoever waits for it.
fn answer(g: &mut Guard, s: &Arc<Sent>, result: i64, reply: Vec<u8>) {
    let phase = s.st.get(g).phase;
    if phase == Phase::Abandoned || phase == Phase::Answered {
        return;
    }
    {
        let r = s.st.get(g);
        r.phase = Phase::Answered;
        r.result = result;
        r.reply = reply;
    }
    match s.kind {
        SentKind::Send => {
            s.sender.st.get(g).answered = true;
            update(g, &s.sender);
        }
        SentKind::Notify => {}
        SentKind::Callback { proc, data } => {
            let to = s.sender.clone();
            if to.alive.load(Ordering::Acquire) {
                let st = to.st.get(g);
                if st.callbacks.try_reserve(1).is_ok() {
                    st.callbacks.push_back(Callback { hwnd: s.hwnd, msg: s.msg, proc, data, result });
                    st.arrived(abi::QS_SENDMESSAGE);
                }
                update(g, &to);
            }
        }
    }
}

/// Answers the sent message the caller (queue `me`) is handling. With
/// `early` (ReplyMessage) the message stays the current one; fails if
/// there is none or it was answered.
pub fn reply(me: &Arc<Queue>, result: i64, data: Vec<u8>, early: bool) -> Result<(), NtStatus> {
    let mut g = dispatcher::lock();
    let st = me.st.get(&mut g);
    let Some(top) = st.receiving.last().cloned() else { return Err(UNSUCCESSFUL) };
    if early {
        if !matches!(top.st.get(&mut g).phase, Phase::Taken) {
            return Err(UNSUCCESSFUL);
        }
    } else {
        me.st.get(&mut g).receiving.pop();
    }
    answer(&mut g, &top, result, data);
    Ok(())
}

/// InSendMessageEx: the ISMEX_* flags of the message the thread handles
/// (0 if none).
pub fn in_send(me: &Arc<Queue>) -> u32 {
    let mut g = dispatcher::lock();
    let top = me.st.get(&mut g).receiving.last().cloned();
    top.map_or(0, |s| s.ismex(&mut g))
}

/// GetQueueStatus(flags): the kinds of input there are (high word) and
/// those new since the last call (low word, then cleared for `flags`).
pub fn status(me: &Arc<Queue>, flags: u32) -> u32 {
    let mut g = dispatcher::lock();
    let t = now();
    let st = me.st.get(&mut g);
    st.refresh(t);
    let cur = st.bits(t) & abi::QS_VALID;
    let new = st.new_status & flags;
    st.new_status &= !flags;
    ((cur & flags) << 16) | new
}

/// The time of the last message the thread took.
pub fn last_time(me: &Arc<Queue>) -> u32 {
    let mut g = dispatcher::lock();
    me.st.get(&mut g).last_time
}

/// MsgWaitForMultipleObjectsEx: waits for `objects` (any or all) and for
/// input of `mask` in the caller's queue (new input unless
/// MWMO_INPUTAVAILABLE). Input counts as index `objects.len()`; it is
/// looked at first.
pub fn msg_wait(me: &Arc<Queue>, objects: &[Waitable], all: bool, deadline: Option<u64>, mask: u32, flags: u32) -> Result<NtStatus, NtStatus> {
    let alertable = flags & abi::MWMO_ALERTABLE != 0;
    let mut list = Vec::new();
    list.try_reserve_exact(objects.len() + 1).map_err(|_| NO_MEMORY)?;
    list.push(Waitable::Queue(me.clone()));
    list.extend(objects.iter().cloned());
    loop {
        let mut g = dispatcher::lock();
        let t = now();
        let st = me.st.get(&mut g);
        st.refresh(t);
        st.mask = mask;
        st.mask_new = flags & abi::MWMO_INPUTAVAILABLE == 0;
        let timer = if mask & abi::QS_TIMER != 0 { st.next_due() } else { None };
        update(&mut g, me);
        let until = match (deadline, timer) {
            (Some(d), Some(x)) => Some(d.min(x)),
            (d, x) => d.or(x),
        };
        let r = dispatcher::wait_locked(g, &list, all, until, alertable, crate::proc::current_killed);
        {
            let mut g = dispatcher::lock();
            me.st.get(&mut g).mask = 0;
            me.header.get(&mut g).signal = 0;
        }
        let s = r?;
        if s == TIMEOUT && deadline.is_none_or(|d| now() < d) {
            continue; // a timer became due: look again
        }
        // Index 0 is the queue: input is reported after the handles.
        let n = objects.len() as NtStatus;
        return Ok(match s {
            s if (WAIT_0..WAIT_0 + 64).contains(&s) && !all => {
                let i = s - WAIT_0;
                if i == 0 { WAIT_0 + n } else { WAIT_0 + i - 1 }
            }
            s if (ABANDONED_WAIT_0..ABANDONED_WAIT_0 + 64).contains(&s) && !all => ABANDONED_WAIT_0 + (s - ABANDONED_WAIT_0 - 1),
            s => s,
        });
    }
}

const WAIT_0: NtStatus = 0;

/// Called as the queue's thread ends: what was sent to it is answered with
/// 0, what it sent is given up, and the queue takes nothing more.
pub fn thread_ending(q: &Arc<Queue>) {
    QUEUES.lock().remove(&q.tid);
    let mut g = dispatcher::lock();
    q.alive.store(false, Ordering::Release);
    let st = q.st.get(&mut g);
    let sent: Vec<Arc<Sent>> = st.sent.drain(..).collect();
    let receiving: Vec<Arc<Sent>> = core::mem::take(&mut st.receiving);
    let outgoing: Vec<Outgoing> = core::mem::take(&mut st.outgoing);
    st.posted.clear();
    st.callbacks.clear();
    st.timers.clear();
    st.quit = None;
    for s in sent.iter().chain(receiving.iter()) {
        answer(&mut g, s, 0, Vec::new());
    }
    for o in &outgoing {
        abandon(&mut g, &o.sent);
    }
    drop(g);
    drop((sent, receiving, outgoing));
}
