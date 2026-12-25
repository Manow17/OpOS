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
//! * Input (keyboard and mouse messages from the raw input thread) has a
//!   queue of its own, looked at after the posted messages and before
//!   WM_QUIT. A mouse move replaces one at the end of the input queue
//!   for the same window. Taking an input message updates the thread's
//!   key state (GetKeyState); every message's point is where the cursor
//!   was when it was posted (GetMessagePos).
//! * WM_INPUT waits in the input queue too, in order with the messages of
//!   the same events. GetRawInputData can read its RAWINPUT once it was
//!   taken and until the thread takes another message, as on Windows
//!   (measured by win/tests/c/rawinput.c).

use crate::ntstatus::*;
use crate::proc::dispatcher::{self, DCell, Guard, Header, Waitable};
use crate::sync::SpinLock;
use alloc::collections::{BTreeMap, VecDeque};
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use opos_winabi::rawinput::{RAW_MAX, WM_INPUT, WM_INPUT_DEVICE_CHANGE};
use opos_winabi::user as abi;

pub const WM_QUIT: u32 = 0x0012;
pub const WM_TIMER: u32 = 0x0113;
pub const WM_SYSTIMER: u32 = 0x0118;
pub const WM_PAINT: u32 = 0x000F;
const WM_NCMOUSEHOVER: u32 = 0x02A0;
const WM_MOUSEHOVER: u32 = 0x02A1;

/// Internal wake bit: the answer the thread waits for in SendMessage came.
const QS_REPLY: u32 = 0x8000_0000;
/// Internal wake bit: an activation event waits ([`post_event`]).
const QS_EVENT: u32 = 0x4000_0000;
const QS_INPUT: u32 = abi::QS_KEY | abi::QS_MOUSEMOVE | abi::QS_MOUSEBUTTON | abi::QS_RAWINPUT;
/// [`Input::flags`] of a WM_INPUT or WM_INPUT_DEVICE_CHANGE (kept from user mode, which gets it as a
/// posted message).
const INPUT_RAW: u32 = 0x100;
/// Most bytes one GetRawInputBuffer hands over.
const RAW_BATCH: usize = 64 << 10;
/// What GetMessage and PeekMessage look at.
const QS_ANY: u32 = abi::QS_POSTMESSAGE | abi::QS_ALLPOSTMESSAGE | abi::QS_TIMER | abi::QS_SENDMESSAGE | abi::QS_PAINT | QS_INPUT | QS_EVENT;
/// Most messages a queue holds (Windows's default USERPostMessageLimit).
pub const POST_LIMIT: usize = 10_000;
/// Most messages sent to a thread without waiting for the answer
/// (SendNotifyMessage, SendMessageCallback) that it holds, and the most
/// data they carry: more is ERROR_NOT_ENOUGH_QUOTA. (Windows takes at
/// least 300000 without a limit of its own.)
pub const SENT_LIMIT: usize = 100_000;
pub const SENT_DATA_LIMIT: usize = 64 << 20;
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
    /// The cursor when it was posted.
    pt: (i32, i32),
}

/// An input message from the raw input thread.
#[derive(Clone, Copy)]
pub struct Input {
    /// The window under the cursor or that captured the mouse (mouse),
    /// the focus or active window (keys).
    pub hwnd: u32,
    /// Keys: the message as delivered. Mouse: the client message.
    pub msg: u32,
    pub wparam: u64,
    /// Keys only (user32 makes the mouse's from the point).
    pub lparam: u64,
    /// The cursor (screen).
    pub x: i32,
    pub y: i32,
    pub time: u32,
    /// `abi::INPUT_*`.
    pub flags: u32,
    /// A mouse move that may replace the one before it.
    pub coalesce: bool,
    /// The key or button (left or right side for shift keys) whose state
    /// changes when the message is taken; 0: none.
    pub vk: u8,
    /// A window of the same thread the cursor left (TrackMouseEvent): its
    /// WM_MOUSELEAVE (WM_NCMOUSELEAVE with `leave_nc`) is posted when this
    /// message is taken, so that it comes after it, as on Windows. 0: none.
    pub leave: u32,
    pub leave_nc: bool,
}

impl Input {
    /// Raw input's message `msg` (it changes no state).
    fn raw(hwnd: u32, msg: u32, wparam: u64, lparam: u64, (x, y): (i32, i32), time: u32) -> Self {
        Self { hwnd, msg, wparam, lparam, x, y, time, flags: INPUT_RAW, coalesce: false, vk: 0, leave: 0, leave_nc: false }
    }

    /// The name of its RAWINPUT, if this is a WM_INPUT.
    fn raw_handle(&self) -> Option<u64> {
        (self.flags & INPUT_RAW != 0 && self.msg == WM_INPUT).then_some(self.lparam)
    }
}

const WM_KEYDOWN: u32 = 0x0100;
const WM_SYSKEYDOWN: u32 = 0x0104;
const WM_MOUSEWHEEL: u32 = 0x020A;
const WM_MOUSEHWHEEL: u32 = 0x020E;
const WM_NCMOUSELEAVE: u32 = 0x02A2;
const WM_MOUSELEAVE: u32 = 0x02A3;

/// The RAWINPUT of a WM_INPUT, named by its lParam.
struct Raw {
    handle: u64,
    bytes: super::rawinput::Bytes,
}

impl Raw {
    /// Its size, as its header says.
    fn size(&self) -> usize {
        u32::from_le_bytes([self.bytes[4], self.bytes[5], self.bytes[6], self.bytes[7]]) as usize
    }
}

/// The next WM_INPUT's lParam.
static NEXT_RAW: AtomicU64 = AtomicU64::new(0x1_0001);

/// Something another thread did that the queue's thread must act on the
/// next time it looks at its queue: `abi::EV_*`, a window and the other
/// thread.
#[derive(Clone, Copy)]
pub struct Event {
    pub kind: u32,
    pub hwnd: u32,
    pub other: u64,
}

/// TrackMouseEvent's hover timer.
#[derive(Clone, Copy)]
struct Hover {
    hwnd: u32,
    /// Where the cursor rested when the timer (re)started, and the
    /// window's client origin (for the message's client coordinates).
    x: i32,
    y: i32,
    origin: (i32, i32),
    period: u64,
    due: u64,
    nc: bool,
    announced: bool,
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

    /// The bytes of data it carries.
    fn data_len(&self) -> usize {
        self.data.as_ref().map_or(0, Vec::len)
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
    /// A system timer (user32's own, as for the caret's blinking): it
    /// makes WM_SYSTIMER, and its ids are apart from the program's.
    system: bool,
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
    /// It has waited once.
    waited: bool,
    last_time: u32,
    last_look: u64,
    /// One of the messages the thread sent was answered since its
    /// SendMessage last looked.
    answered: bool,
    /// The thread's windows that need WM_PAINT ([`paint_need`]).
    paints: u32,
    input: VecDeque<Input>,
    /// How many of `input` there are of each kind ([`INPUT_KINDS`]).
    kinds: [usize; INPUT_KINDS.len()],
    /// The RAWINPUTs of the WM_INPUTs in `input`, in their order, and that
    /// of the last message taken, if it was one.
    raw: VecDeque<Raw>,
    raw_now: Option<Raw>,
    /// The thread's key state (GetKeyState): bit 0x80 down, bit 1
    /// toggled.
    keys: [u8; 256],
    /// The point of the last message the thread took (GetMessagePos).
    last_pt: (i32, i32),
    /// The last mouse input message the thread took (HTTRANSPARENT passes
    /// it on).
    last_input: Option<Input>,
    hover: Option<Hover>,
    events: VecDeque<Event>,
    /// The bytes of data `sent` carries.
    sent_bytes: usize,
    /// How many of `posted` are WM_HOTKEY (which also make QS_HOTKEY, as
    /// on Windows, whoever posted them).
    hot: usize,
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

/// A queue for thread `tid` of process `pid` (the self-tests make some of
/// nobody's).
pub fn new_queue(tid: u64, pid: u64) -> Arc<Queue> {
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
            waited: false,
            last_time: 0,
            last_look: now(),
            answered: false,
            paints: 0,
            input: VecDeque::new(),
            kinds: [0; INPUT_KINDS.len()],
            raw: VecDeque::new(),
            raw_now: None,
            keys: [0; 256],
            last_pt: (0, 0),
            last_input: None,
            hover: None,
            events: VecDeque::new(),
            sent_bytes: 0,
            hot: 0,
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

/// Whether a thread of process `pid` has waited for messages.
pub fn was_idle(pid: u64) -> bool {
    let of_process: Vec<_> = QUEUES.lock().values().filter(|q| q.pid == pid).cloned().collect();
    let mut g = dispatcher::lock();
    of_process.iter().any(|q| q.st.get(&mut g).waited)
}

impl State {
    /// The kinds of input there are now.
    fn bits(&self, t: u64) -> u32 {
        let mut b = 0;
        if !self.posted.is_empty() || self.quit.is_some() {
            b |= abi::QS_POSTMESSAGE | abi::QS_ALLPOSTMESSAGE;
        }
        if self.hot > 0 {
            b |= abi::QS_HOTKEY;
        }
        if !self.sent.is_empty() || !self.callbacks.is_empty() {
            b |= abi::QS_SENDMESSAGE;
        }
        if self.timers.iter().any(|x| x.due <= t) || self.hover.is_some_and(|h| h.due <= t) {
            b |= abi::QS_TIMER;
        }
        for (n, kind) in self.kinds.iter().zip(INPUT_KINDS) {
            if *n > 0 {
                b |= kind;
            }
        }
        if self.answered {
            b |= QS_REPLY;
        }
        if !self.events.is_empty() {
            b |= QS_EVENT;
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
        if let Some(h) = &mut self.hover {
            if h.due <= t && !h.announced {
                h.announced = true;
                self.new_wait |= abi::QS_TIMER;
                self.new_status |= abi::QS_TIMER;
            }
        }
    }

    /// The earliest time a timer not yet reported becomes due.
    fn next_due(&self) -> Option<u64> {
        let hover = self.hover.filter(|h| !h.announced).map(|h| h.due);
        self.timers.iter().filter(|x| !x.announced).map(|x| x.due).chain(hover).min()
    }

    fn arrived(&mut self, bits: u32) {
        self.new_wait |= bits;
        self.new_status |= bits;
    }

    /// Queues input message `i`; false if the queue is full. Raw input
    /// counts apart: a mouse fills the queue of a thread that is busy for
    /// 10 s, and the release of a key or button must still find room.
    fn push_input(&mut self, i: Input) -> bool {
        let kind = kind_index(&i);
        let raw = self.kinds[RAW_KIND];
        let waiting = if kind == RAW_KIND { raw } else { self.input.len() - raw };
        if waiting >= POST_LIMIT || self.input.try_reserve(1).is_err() {
            return false;
        }
        self.kinds[kind] += 1;
        self.input.push_back(i);
        self.arrived(input_kind(&i));
        true
    }

    /// Counts the kinds again after `input` lost some.
    fn recount(&mut self) {
        self.kinds = [0; INPUT_KINDS.len()];
        for i in &self.input {
            self.kinds[kind_index(i)] += 1;
        }
    }

    /// The thread took a message: `raw` is the handle of a WM_INPUT, whose
    /// data it may read now; what it could read before is gone.
    fn took(&mut self, time: u32, raw: Option<u64>) {
        self.last_time = time;
        self.raw_now = raw.and_then(|h| self.raw.binary_search_by_key(&h, |r| r.handle).ok()).and_then(|i| self.raw.remove(i));
    }

    /// Drops the data of WM_INPUTs that left the queue without being taken.
    fn raw_prune(&mut self) {
        // (Both are in the order of the handles.)
        let mut waiting = self.input.iter().filter_map(Input::raw_handle).peekable();
        self.raw.retain(|r| {
            while waiting.next_if(|&h| h < r.handle).is_some() {}
            waiting.peek() == Some(&r.handle)
        });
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
        st.waited = true;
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
    st.posted.push_back(Posted { hwnd, msg, wparam, lparam, time: ms_now(), pt: super::router::position() });
    let hot = if msg == abi::WM_HOTKEY {
        st.hot += 1;
        abi::QS_HOTKEY
    } else {
        0
    };
    st.arrived(abi::QS_POSTMESSAGE | abi::QS_ALLPOSTMESSAGE | hot);
    update(&mut g, q);
    Ok(())
}

/// The QS_* kinds of input messages.
const INPUT_KINDS: [u32; 4] = [abi::QS_KEY, abi::QS_MOUSEMOVE, abi::QS_MOUSEBUTTON, abi::QS_RAWINPUT];
/// QS_RAWINPUT's place among them.
const RAW_KIND: usize = 3;

fn kind_index(i: &Input) -> usize {
    if i.flags & INPUT_RAW != 0 {
        RAW_KIND
    } else if i.flags & abi::INPUT_MOUSE == 0 {
        0
    } else if i.msg == super::router::WM_MOUSEMOVE {
        1
    } else {
        2
    }
}

/// The QS_* kind of an input message.
fn input_kind(i: &Input) -> u32 {
    INPUT_KINDS[kind_index(i)]
}

/// The raw input thread posts a WM_INPUT for window `hwnd` with its
/// RAWINPUT (`bytes`) and wParam `code` (dropped as [`post_input`] does).
pub fn post_raw(q: &Arc<Queue>, hwnd: u32, code: u64, bytes: &super::rawinput::Bytes, at: (i32, i32), time: u32) {
    let handle = NEXT_RAW.fetch_add(2, Ordering::Relaxed);
    let mut raw = Raw { handle, bytes: *bytes };
    raw.bytes[16..24].copy_from_slice(&code.to_le_bytes());
    let mut g = dispatcher::lock();
    if !q.alive.load(Ordering::Acquire) {
        return;
    }
    let st = q.st.get(&mut g);
    if st.raw.try_reserve(1).is_err() {
        return;
    }
    if st.push_input(Input::raw(hwnd, WM_INPUT, code, handle, at, time)) {
        st.raw.push_back(raw);
        // A mouse move at the end stays there: Windows makes its message
        // only when another one follows, or the thread asks.
        let n = st.input.len();
        if n >= 2 && st.input[n - 2].coalesce {
            st.input.swap(n - 2, n - 1);
        }
        update(&mut g, q);
    }
}

/// Posts WM_INPUT_DEVICE_CHANGE: raw input device `device` came or went
/// (`what`: GIDC_*). It waits with the WM_INPUTs, not the posted messages.
pub fn post_device_change(q: &Arc<Queue>, hwnd: u32, what: u64, device: u32) {
    let (at, time) = (super::router::position(), ms_now());
    let mut g = dispatcher::lock();
    if !q.alive.load(Ordering::Acquire) {
        return;
    }
    if q.st.get(&mut g).push_input(Input::raw(hwnd, WM_INPUT_DEVICE_CHANGE, what, u64::from(device), at, time)) {
        update(&mut g, q);
    }
}

/// GetRawInputData: the RAWINPUT with this handle and its size, if it is
/// that of the last message the caller took.
pub fn raw_data(me: &Arc<Queue>, handle: u64) -> Option<(super::rawinput::Bytes, usize)> {
    let mut g = dispatcher::lock();
    let r = me.st.get(&mut g).raw_now.as_ref().filter(|r| r.handle == handle)?;
    Some((r.bytes, r.size().min(RAW_MAX)))
}

/// GetRawInputBuffer(NULL): the size of the first RAWINPUT waiting (0:
/// none).
pub fn raw_first(me: &Arc<Queue>) -> usize {
    let mut g = dispatcher::lock();
    me.st.get(&mut g).raw.front().map_or(0, Raw::size)
}

/// GetRawInputBuffer: takes the RAWINPUTs waiting, as many as fit in
/// `room` bytes, one after the other, and their WM_INPUTs; how many.
pub fn raw_take(me: &Arc<Queue>, room: usize) -> Result<(Vec<u8>, usize), NtStatus> {
    let room = room.min(RAW_BATCH);
    let mut out = Vec::new();
    out.try_reserve_exact(room).map_err(|_| NO_MEMORY)?;
    let mut g = dispatcher::lock();
    let st = me.st.get(&mut g);
    let (mut count, mut last) = (0, 0);
    while let Some(r) = st.raw.pop_front_if(|r| out.len() + r.size() <= room) {
        out.extend_from_slice(&r.bytes[..r.size()]);
        (count, last) = (count + 1, r.handle);
    }
    if count > 0 {
        st.input.retain(|i| i.raw_handle().is_none_or(|h| h > last));
        st.recount();
    }
    Ok((out, count))
}

/// The raw input thread posts input message `i` to `q` (dropped if the
/// queue is full or its thread is gone). As on Windows (measured by
/// win/tests/c/insend.c and rawinput.c), if
/// they agree on the window:
/// * a mouse move takes the place of one at the end of the input queue, or
///   before WM_INPUTs there (it comes after them);
/// * a key going down again (a repeat) while its WM_KEYDOWN or
///   WM_SYSKEYDOWN is at the very end adds one to that message's repeat
///   count instead of queueing another;
/// * a wheel turning on adds to its message, also before WM_INPUTs and
///   mouse moves, which takes the new time and point but stays in place.
pub fn post_input(q: &Arc<Queue>, i: Input) {
    let mut g = dispatcher::lock();
    if !q.alive.load(Ordering::Acquire) {
        return;
    }
    let st = q.st.get(&mut g);
    let wheel = matches!(i.msg, WM_MOUSEWHEEL | WM_MOUSEHWHEEL) && i.flags & abi::INPUT_MOUSE != 0;
    let passed = |x: &Input| x.flags & INPUT_RAW != 0 || (wheel && x.msg == super::router::WM_MOUSEMOVE);
    if let Some(at) = st.input.iter().rposition(|x| !passed(x)) {
        let at_end = at + 1 == st.input.len();
        let last = &mut st.input[at];
        if wheel && last.msg == i.msg && last.hwnd == i.hwnd && last.flags == i.flags && last.wparam as u16 == i.wparam as u16 {
            let turn = |w: u64| (w >> 16) as i16;
            if let Some(sum) = turn(last.wparam).checked_add(turn(i.wparam)) {
                last.wparam = (last.wparam & 0xFFFF) | (u64::from(sum as u16) << 16);
                (last.x, last.y, last.time) = (i.x, i.y, i.time);
                st.arrived(abi::QS_MOUSEBUTTON);
                update(&mut g, q);
                return;
            }
        }
        if i.coalesce && last.coalesce && last.msg == i.msg && last.hwnd == i.hwnd && last.flags == i.flags {
            let leave = if i.leave != 0 { (i.leave, i.leave_nc) } else { (last.leave, last.leave_nc) };
            let mut i = i;
            (i.leave, i.leave_nc) = leave;
            st.input.remove(at);
            st.input.push_back(i);
            st.arrived(abi::QS_MOUSEMOVE);
            update(&mut g, q);
            return;
        }
        let repeat = at_end
            && matches!(i.msg, WM_KEYDOWN | WM_SYSKEYDOWN)
            && last.msg == i.msg
            && last.hwnd == i.hwnd
            && last.wparam == i.wparam
            && last.flags == i.flags
            && (last.lparam >> 16) & 0x3FFF == (i.lparam >> 16) & 0x3FFF
            && last.lparam & 0xFFFF < 0xFFFF;
        if repeat {
            last.lparam += 1;
            st.arrived(abi::QS_KEY);
            update(&mut g, q);
            return;
        }
    }
    if st.push_input(i) {
        update(&mut g, q);
    }
}

/// Queues activation event `e` for `q`'s thread.
pub fn post_event(q: &Arc<Queue>, e: Event) {
    let mut g = dispatcher::lock();
    if !q.alive.load(Ordering::Acquire) {
        return;
    }
    let st = q.st.get(&mut g);
    if st.events.try_reserve(1).is_err() {
        return;
    }
    st.events.push_back(e);
    st.arrived(QS_EVENT);
    update(&mut g, q);
}

/// HTTRANSPARENT: the last mouse input message `q`'s thread took.
pub fn last_input(q: &Arc<Queue>) -> Option<Input> {
    let mut g = dispatcher::lock();
    q.st.get(&mut g).last_input
}

/// TrackMouseEvent(TME_HOVER): starts `q`'s hover timer for `hwnd` with
/// the cursor at (`x`, `y`).
pub fn arm_hover(q: &Arc<Queue>, hwnd: u32, x: i32, y: i32, origin: (i32, i32), ms: u32, nc: bool) {
    let period = ms_to_ticks(u64::from(ms.max(1)));
    let mut g = dispatcher::lock();
    q.st.get(&mut g).hover = Some(Hover { hwnd, x, y, origin, period, due: now() + period, nc, announced: false });
    update(&mut g, q);
}

/// The cursor moved to (`x`, `y`) over `hwnd`: its hover timer starts
/// again if the cursor left the hover rectangle.
pub fn hover_moved(q: &Arc<Queue>, hwnd: u32, x: i32, y: i32, t: u64) {
    let mut g = dispatcher::lock();
    let st = q.st.get(&mut g);
    if let Some(h) = &mut st.hover {
        let half = super::router::HOVER_SIZE / 2;
        if h.hwnd == hwnd && ((x - h.x).abs() > half || (y - h.y).abs() > half) {
            h.x = x;
            h.y = y;
            h.due = t + h.period;
            h.announced = false;
        }
    }
}

/// Stops `q`'s hover timer for `hwnd`.
pub fn cancel_hover(q: &Arc<Queue>, hwnd: u32) {
    let mut g = dispatcher::lock();
    let st = q.st.get(&mut g);
    if st.hover.is_some_and(|h| h.hwnd == hwnd) {
        st.hover = None;
    }
}

/// Whether `q`'s hover timer runs for `hwnd`, and its time (ms).
pub fn hover_of(q: &Arc<Queue>, hwnd: u32) -> Option<u32> {
    let mut g = dispatcher::lock();
    let h = q.st.get(&mut g).hover.filter(|h| h.hwnd == hwnd)?;
    Some(crate::time::ticks_to_us(h.period).div_ceil(1000) as u32)
}

/// GetKeyState: the thread's state of `vk`.
pub fn key_state(q: &Arc<Queue>, vk: u8) -> u8 {
    let mut g = dispatcher::lock();
    q.st.get(&mut g).keys[usize::from(vk)]
}

/// GetKeyboardState and SetKeyboardState.
pub fn keyboard(q: &Arc<Queue>, set: Option<&[u8; 256]>) -> [u8; 256] {
    let mut g = dispatcher::lock();
    let st = q.st.get(&mut g);
    if let Some(k) = set {
        st.keys = *k;
    }
    st.keys
}

/// GetMessagePos: the point of the last message the thread took.
pub fn message_pos(q: &Arc<Queue>) -> (i32, i32) {
    let mut g = dispatcher::lock();
    q.st.get(&mut g).last_pt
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
    st.hot = st.posted.iter().filter(|m| m.msg == abi::WM_HOTKEY).count();
    st.timers.retain(|t| t.hwnd != hwnd);
    // Key messages go to the focus window as it is when they are taken. A
    // mouse message dropped with a leave for another window passes it on
    // to the next message (or posts it if there is none).
    let mut leave = None;
    st.input.retain_mut(|m| {
        if m.leave == hwnd {
            m.leave = 0;
        }
        if let Some((l, nc)) = leave.take() {
            if m.leave == 0 {
                (m.leave, m.leave_nc) = (l, nc);
            } else {
                leave = Some((l, nc));
            }
        }
        let keep = m.hwnd != hwnd || m.flags & (abi::INPUT_MOUSE | INPUT_RAW) == 0;
        if !keep && m.leave != 0 {
            leave = Some((m.leave, m.leave_nc));
        }
        keep
    });
    st.recount();
    st.raw_prune();
    if let Some((l, nc)) = leave {
        if st.posted.len() < POST_LIMIT && st.posted.try_reserve(1).is_ok() {
            let msg = if nc { WM_NCMOUSELEAVE } else { WM_MOUSELEAVE };
            st.posted.push_back(Posted { hwnd: l, msg, wparam: 0, lparam: 0, time: ms_now(), pt: super::router::position() });
        }
    }
    if st.hover.is_some_and(|h| h.hwnd == hwnd) {
        st.hover = None;
    }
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

/// The most timers a thread may have. Windows stops a process at its quota
/// of 10000 USER objects (windows, menus, timers...): ERROR_NO_MORE_USER_HANDLES.
/// Below the 0x7F00 ids thread timers are given, so a free id is always found.
const MAX_TIMERS: usize = 10_000;

/// SetTimer on `q` (the thread of window `hwnd`, or the caller for a
/// thread timer, `hwnd` 0): a timer with the same window and id is
/// replaced. Returns the timer's id (thread timers get one of their own
/// unless `id` names one of the thread's).
pub fn set_timer(q: &Arc<Queue>, hwnd: u32, id: u64, elapse_ms: u64, proc: u64, system: bool) -> Result<u64, NtStatus> {
    let period = ms_to_ticks(elapse_ms.clamp(TIMER_MIN_MS, TIMER_MAX_MS));
    let mut g = dispatcher::lock();
    let st = q.st.get(&mut g);
    let t = now();
    if let Some(x) = st.timers.iter_mut().find(|x| x.hwnd == hwnd && x.id == id && x.system == system && (hwnd != 0 || id != 0)) {
        x.period = period;
        x.due = t + period;
        x.proc = proc;
        x.announced = false;
        return Ok(id);
    }
    if st.timers.len() >= MAX_TIMERS {
        return Err(abi::win32_error(1158)); // ERROR_NO_MORE_USER_HANDLES
    }
    let id = if hwnd != 0 {
        id
    } else {
        loop {
            let n = NEXT_TIMER_ID.fetch_sub(1, Ordering::Relaxed);
            let n = 0x100 + n % 0x7F00;
            if !st.timers.iter().any(|x| x.hwnd == 0 && x.id == n && !x.system) {
                break n;
            }
        }
    };
    st.timers.try_reserve(1).map_err(|_| NO_MEMORY)?;
    st.timers.insert(0, Timer { hwnd, id, period, due: t + period, proc, announced: false, system });
    Ok(id)
}

/// KillTimer: false if there is no such timer.
pub fn kill_timer(q: &Arc<Queue>, hwnd: u32, id: u64, system: bool) -> bool {
    let mut g = dispatcher::lock();
    let st = q.st.get(&mut g);
    let before = st.timers.len();
    st.timers.retain(|x| !(x.hwnd == hwnd && x.id == id && x.system == system));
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

    /// Whether input message `i` may match: a mouse message's range is
    /// checked for the forms user32 may turn it into (non-client, double
    /// click).
    fn input_ok(&self, i: &Input) -> bool {
        // (Any kind of input asked for finds WM_INPUT.)
        let kind = if i.flags & INPUT_RAW != 0 { QS_INPUT } else { input_kind(i) };
        if !self.hwnd_ok(i.hwnd) || !self.kind(kind) {
            return false;
        }
        if i.flags & abi::INPUT_MOUSE == 0 || self.msg_ok(i.msg) {
            return self.msg_ok(i.msg);
        }
        let nc = match i.msg {
            0x0200..=0x0209 => Some(i.msg - 0x0160),
            0x020B..=0x020D => Some(i.msg - 0x0160),
            _ => None,
        };
        let dbl = matches!(i.msg, 0x0201 | 0x0204 | 0x0207 | 0x020B).then_some(i.msg + 2);
        nc.is_some_and(|m| self.msg_ok(m) || self.msg_ok(m + 2)) || dbl.is_some_and(|m| self.msg_ok(m))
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
    /// An input message, and its `abi::INPUT_*` flags.
    Input(abi::Message, u32),
    /// An activation event (taken whatever the filter).
    Event(Event),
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
            // (Activation by another thread wakes it too.)
            if wait(g, q, abi::QS_VALID | QS_EVENT, true, deadline)? == THREAD_IS_TERMINATING {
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
                st.sent_bytes -= s.data_len();
                st.receiving.try_reserve(1).map_err(|_| NO_MEMORY)?;
                st.receiving.push(s.clone());
                s.st.get(&mut g).phase = Phase::Taken;
                return Ok(Got::Sent(s));
            }
        }
        let st = q.st.get(&mut g);
        if let Some(e) = st.events.pop_front() {
            return Ok(Got::Event(e));
        }
        // (PM_QS_HOTKEY alone finds WM_HOTKEY among the posted messages.)
        let hot_only = !f.kind(abi::QS_POSTMESSAGE);
        if f.kind(abi::QS_POSTMESSAGE | abi::QS_HOTKEY) {
            if let Some(i) = st.posted.iter().position(|m| f.hwnd_ok(m.hwnd) && f.msg_ok(m.msg) && (!hot_only || m.msg == abi::WM_HOTKEY)) {
                let m = if remove { st.posted.remove(i).unwrap() } else { st.posted[i] };
                if remove {
                    st.took(m.time, None);
                    st.last_pt = m.pt;
                    if m.msg == abi::WM_HOTKEY {
                        st.hot -= 1;
                    }
                }
                return Ok(Got::Posted(abi::Message { hwnd: u64::from(m.hwnd), message: m.msg, time: m.time, wparam: m.wparam, lparam: m.lparam, pt_x: m.pt.0, pt_y: m.pt.1 }));
            }
        }
        if let Some(i) = st.input.iter().position(|m| f.input_ok(m)) {
            let m = if remove { st.input.remove(i).unwrap() } else { st.input[i] };
            if remove {
                st.kinds[kind_index(&m)] -= 1;
                st.took(m.time, m.raw_handle());
                st.last_pt = (m.x, m.y);
                if m.vk != 0 {
                    let down = matches!(m.msg, 0x0100 | 0x0104 | 0x0201 | 0x0204 | 0x0207 | 0x020B);
                    super::router::update_keys(&mut st.keys, m.vk, down);
                }
                if m.flags & abi::INPUT_MOUSE != 0 {
                    st.last_input = Some(m);
                }
                if m.leave != 0 && st.posted.len() < POST_LIMIT && st.posted.try_reserve(1).is_ok() {
                    let msg = if m.leave_nc { WM_NCMOUSELEAVE } else { WM_MOUSELEAVE };
                    st.posted.push_back(Posted { hwnd: m.leave, msg, wparam: 0, lparam: 0, time: ms_now(), pt: super::router::position() });
                    st.arrived(abi::QS_POSTMESSAGE | abi::QS_ALLPOSTMESSAGE);
                }
            }
            let msg = abi::Message { hwnd: u64::from(m.hwnd), message: m.msg, time: m.time, wparam: m.wparam, lparam: m.lparam, pt_x: m.x, pt_y: m.y };
            if m.flags & INPUT_RAW != 0 {
                // Complete as it is: user32 has nothing to do for it.
                return Ok(Got::Posted(msg));
            }
            return Ok(Got::Input(msg, m.flags | if remove { abi::INPUT_REMOVED } else { 0 }));
        }
        if f.kind(abi::QS_POSTMESSAGE) {
            if st.posted.is_empty() {
                if let Some(code) = st.quit {
                    if remove {
                        st.quit = None;
                    }
                    let time = ms_now();
                    if remove {
                        st.took(time, None);
                    }
                    return Ok(Got::Posted(abi::Message { hwnd: 0, message: WM_QUIT, time, wparam: code as u32 as u64, lparam: 0, pt_x: 0, pt_y: 0 }));
                }
            }
        }
        if f.paint && st.paints > 0 && f.kind(abi::QS_PAINT) && f.msg_ok(WM_PAINT) && f.hwnds.as_ref().is_none_or(|v| !v.is_empty()) {
            return Ok(Got::Paint);
        }
        if f.kind(abi::QS_TIMER) {
            if let Some(x) = st.timers.iter_mut().find(|x| x.due <= t && f.hwnd_ok(x.hwnd) && f.msg_ok(if x.system { WM_SYSTIMER } else { WM_TIMER })) {
                let message = if x.system { WM_SYSTIMER } else { WM_TIMER };
                let m = abi::Message { hwnd: u64::from(x.hwnd), message, time: ms_now(), wparam: x.id, lparam: x.proc, pt_x: 0, pt_y: 0 };
                if remove {
                    x.due = t + x.period;
                    x.announced = false;
                    st.took(m.time, None);
                }
                return Ok(Got::Posted(m));
            }
            if let Some(h) = st.hover.filter(|h| h.due <= t && f.hwnd_ok(h.hwnd) && f.msg_ok(if h.nc { WM_NCMOUSEHOVER } else { WM_MOUSEHOVER })) {
                let (x, y) = super::router::position();
                let (msg, wparam, (px, py)) = if h.nc { (WM_NCMOUSEHOVER, 0, (x, y)) } else { (WM_MOUSEHOVER, u64::from(super::router::mk()), (x - h.origin.0, y - h.origin.1)) };
                let lparam = u64::from(px as u16) | (u64::from(py as u16) << 16);
                let m = abi::Message { hwnd: u64::from(h.hwnd), message: msg, time: ms_now(), wparam, lparam, pt_x: x, pt_y: y };
                if remove {
                    st.hover = None;
                    st.took(m.time, None);
                    st.last_pt = (x, y);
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
        if !matches!(s.kind, SentKind::Send) && (st.sent.len() >= SENT_LIMIT || st.sent_bytes + s.data_len() > SENT_DATA_LIMIT) {
            return Err(abi::win32_error(1816)); // ERROR_NOT_ENOUGH_QUOTA
        }
        st.sent.try_reserve(1).map_err(|_| NO_MEMORY)?;
        st.sent_bytes += s.data_len();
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
            st.sent_bytes -= s.data_len();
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
            let t = s.target.st.get(g);
            let before = t.sent.len();
            t.sent.retain(|x| !Arc::ptr_eq(x, s));
            if t.sent.len() != before {
                t.sent_bytes -= s.data_len();
            }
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
/// those new since the last call (low word). What it told of is no longer
/// new, for a wait either.
pub fn status(me: &Arc<Queue>, flags: u32) -> u32 {
    let mut g = dispatcher::lock();
    let t = now();
    let st = me.st.get(&mut g);
    st.refresh(t);
    let cur = st.bits(t) & abi::QS_VALID;
    let new = st.new_status & flags;
    st.new_status &= !flags;
    st.new_wait &= !flags;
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
        // Activation by another thread wakes the wait whatever the mask, as
        // on Windows (user32 then acts on it as the thread looks at its
        // queue).
        st.mask = mask | QS_EVENT;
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
        // An activation event wakes one wait (the thread acts on it when
        // it next looks at its queue).
        if s == WAIT_0 && !all {
            let mut g = dispatcher::lock();
            me.st.get(&mut g).new_wait &= !QS_EVENT;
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
    st.sent_bytes = 0;
    let receiving: Vec<Arc<Sent>> = core::mem::take(&mut st.receiving);
    let outgoing: Vec<Outgoing> = core::mem::take(&mut st.outgoing);
    st.posted.clear();
    st.hot = 0;
    st.callbacks.clear();
    st.timers.clear();
    st.input.clear();
    st.recount();
    st.raw.clear();
    st.raw_now = None;
    st.hover = None;
    st.events.clear();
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
