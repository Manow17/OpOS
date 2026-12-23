//! Telling a program what changed: IAudioSessionEvents,
//! IAudioSessionNotification and IAudioEndpointVolumeCallback.
//!
//! Measured on Windows 11 (`wasevnt.c`): callbacks come on another thread,
//! one after another in the order of the changes, also to who made them; a
//! callback registered twice is called twice; a null context arrives as a
//! pointer to zeros; releasing the object a callback was registered with
//! ends that; when a process ends its sessions become inactive, then expire.
//! Taking back an IAudioSessionNotification waits for a call in progress, to
//! whichever of them, except inside one; taking back an IAudioSessionEvents
//! does not wait, not even for its own call (`wasunreg.c`). For
//! IAudioEndpointVolumeCallback that is not measured, as it would take a
//! change of the PC's volume; it does not wait here.
//! A session's callbacks may use COM in a program that has only entered
//! single-threaded apartments: their thread is in the multithreaded one
//! without having called CoInitializeEx (`wasunreg.c`). Registering for the
//! device's volume makes no such apartment.
//!
//! What this process changes is put into the queue where it is changed. What
//! others change is found by a thread that lives as long as somebody is
//! registered (`watch`): it waits for the kernel's serial to move, which
//! `Control::cancel` ends, and compares the sessions with those last told
//! (`State::look`). The queue is emptied by a thread that starts when there
//! is something in it and ends when there is nothing (`deliver`), so there
//! is one caller at a time.

use crate::object::Theirs;
use crate::os::{self, Condition};
use crate::session;
use crate::state::{CHANNELS, Key, STATE, State, same};
use alloc::boxed::Box;
use alloc::collections::VecDeque;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::ffi::c_void;
use opos_audioclient::Control;
use opos_com::{Guid, S_OK, Unknown, release};
use opos_winabi::audio::{Level, MAX_CHANNELS, Session};

/// The longest `finish_call` waits, in ms. Only a process that ends needs a
/// limit: its other threads are gone, one maybe in a callback.
const PATIENCE: u32 = 2_000;

/// Woken when a call of an IAudioSessionNotification has returned.
static CALLED: Condition = Condition::new();

pub const NO_CONTEXT: Guid = Guid { a: 0, b: 0, c: 0, d: [0; 8] };

pub const INACTIVE: i32 = 0;
pub const ACTIVE: i32 = 1;
pub const EXPIRED: i32 = 2;

/// What a callback was registered for.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Session(Key),
    /// New sessions.
    Sessions,
    Master,
}

/// What a callback is told. A GUID at the end is the change's context.
#[derive(Clone)]
pub enum What {
    Name(Vec<u16>, Guid),
    Icon(Vec<u16>, Guid),
    Volume(Level, Guid),
    /// All volumes, and which one changed.
    Channels([f32; MAX_CHANNELS], u32, Guid),
    Grouping(Guid, Guid),
    State(i32),
    Created(Box<Session>),
    Master(Level, Guid),
}

struct Listener {
    number: u64,
    /// The address of the object it was registered with.
    owner: usize,
    source: Source,
    callback: Arc<Theirs>,
}

/// The kernel's state as last told.
struct Told {
    master: Level,
    sessions: Vec<Session>,
}

pub struct Events {
    listeners: Vec<Listener>,
    /// Numbers of listeners and what they are to be told, in order.
    queue: VecDeque<(u64, What)>,
    /// There while anybody is registered.
    told: Option<Told>,
    next: u64,
    /// What the watching thread waits with, for itself alone: calls on one
    /// handle wait for each other, and a cancelled one stays so.
    watcher: Option<Arc<Control>>,
    delivering: bool,
    /// The delivering thread, while it is in an IAudioSessionNotification.
    calling: Option<u32>,
}

impl Events {
    pub const fn new() -> Events {
        Events { listeners: Vec::new(), queue: VecDeque::new(), told: None, next: 0, watcher: None, delivering: false, calling: None }
    }

    /// Lets everybody registered for `source` be told.
    pub fn tell(&mut self, source: Source, what: &What) {
        for l in self.listeners.iter().filter(|l| l.source == source) {
            self.queue.push_back((l.number, what.clone()));
        }
        if !self.queue.is_empty() && !self.delivering {
            // Without a thread the next change tries again.
            self.delivering = os::spawn(deliver, core::ptr::null_mut());
        }
    }

    /// This process changed a session and tells it itself.
    pub fn heard(&mut self, key: Key, change: impl FnOnce(&mut Session)) {
        if let Some(s) = self.told.as_mut().and_then(|t| t.sessions.iter_mut().find(|s| Key::of(s) == key)) {
            change(s);
        }
    }

    pub fn heard_master(&mut self, level: Level) {
        if let Some(t) = &mut self.told {
            t.master = level;
        }
    }
}

impl State {
    /// Tells what has changed in the kernel since the last time, if anybody
    /// listens; the kernel's serial.
    pub fn look(&mut self) -> Result<u32, i32> {
        if self.events.listeners.is_empty() {
            return Ok(0);
        }
        let (levels, sessions) = self.levels()?;
        let now = Told { master: levels.master, sessions };
        if let Some(before) = self.events.told.take() {
            self.compare(&before, &now);
        }
        self.events.told = Some(now);
        Ok(levels.serial)
    }

    fn compare(&mut self, before: &Told, now: &Told) {
        if !same(&before.master, &now.master) {
            self.events.tell(Source::Master, &What::Master(now.master, NO_CONTEXT));
        }
        for s in &now.sessions {
            let source = Source::Session(Key::of(s));
            let Some(old) = before.sessions.iter().find(|o| Key::of(o) == Key::of(s)) else {
                self.events.tell(Source::Sessions, &What::Created(Box::new(*s)));
                continue;
            };
            if old.name != s.name {
                let name = self.name(s);
                self.events.tell(source, &What::Name(name, NO_CONTEXT));
            }
            if !same(&old.level, &s.level) {
                self.events.tell(source, &What::Volume(s.level, NO_CONTEXT));
            }
            if (old.active != 0) != (s.active != 0) {
                self.events.tell(source, &What::State(if s.active != 0 { ACTIVE } else { INACTIVE }));
            }
        }
        // Sessions go when their process ends.
        for old in &before.sessions {
            if now.sessions.iter().any(|s| Key::of(s) == Key::of(old)) {
                continue;
            }
            let source = Source::Session(Key::of(old));
            if old.active != 0 {
                self.events.tell(source, &What::State(INACTIVE));
            }
            self.events.tell(source, &What::State(EXPIRED));
        }
    }
}

/// Registers a callback with the object at `owner`.
///
/// # Safety
/// `callback` is a living object's interface pointer, of the interface that
/// belongs to `source`.
pub unsafe fn listen(owner: usize, source: Source, callback: *mut c_void) -> i32 {
    // SAFETY: the caller's word. Made, and on failure dropped, without the
    // lock: both call the program.
    let callback = Arc::new(unsafe { Theirs::new(callback) });
    if source != Source::Master {
        os::keep_apartment();
    }
    let mut st = STATE.lock();
    // What came before is not for the new one.
    if let Err(e) = st.look() {
        return e;
    }
    let number = st.events.next;
    st.events.next += 1;
    st.events.listeners.push(Listener { number, owner, source, callback });
    if st.events.told.is_none() {
        // The first one: from here on.
        if let Err(e) = st.look() {
            let listener = st.events.listeners.pop();
            drop(st);
            drop(listener);
            return e;
        }
    }
    if st.events.watcher.is_none() {
        // Without the thread it still hears what this process does.
        st.events.watcher = Control::open().ok().map(Arc::new).filter(start_watching);
    }
    S_OK
}

fn start_watching(control: &Arc<Control>) -> bool {
    let theirs = Arc::into_raw(control.clone());
    let started = os::spawn(watch, theirs as *mut c_void);
    if !started {
        // SAFETY: the reference no thread took.
        drop(unsafe { Arc::from_raw(theirs) });
    }
    started
}

/// Removes the listeners `which` picks; how many there were. They are told
/// nothing more, but for what the delivering thread has already taken from
/// the queue: that keeps the callback alive until it has been called.
fn remove(mut which: impl FnMut(&Listener) -> bool) -> usize {
    let mut st = STATE.lock();
    let mut gone = Vec::new();
    let mut k = 0;
    while k < st.events.listeners.len() {
        if which(&st.events.listeners[k]) {
            gone.push(st.events.listeners.remove(k));
        } else {
            k += 1;
        }
    }
    if st.events.listeners.is_empty() {
        st.events.told = None;
        if let Some(control) = st.events.watcher.take() {
            control.cancel();
        }
    }
    // Releasing a callback calls the program: without the lock.
    drop(st);
    gone.len()
}

/// Takes back one registration of `callback` with the object at `owner`;
/// whether there was one.
pub fn unlisten(owner: usize, callback: *mut c_void) -> bool {
    let mut left = 1;
    remove(|l| {
        let this = left != 0 && l.owner == owner && l.callback.raw() == callback;
        left -= usize::from(this);
        this
    }) != 0
}

/// Waits until no IAudioSessionNotification is being called, unless it is
/// this thread that is in the call.
pub fn finish_call() {
    let me = os::thread_id();
    let mut st = STATE.lock();
    while st.events.calling.is_some_and(|t| t != me) {
        if !st.wait(&CALLED, PATIENCE) {
            break;
        }
    }
}

/// Takes back every registration of `callback` with the object at `owner`,
/// as IAudioEndpointVolume does.
pub fn unlisten_all(owner: usize, callback: *mut c_void) {
    remove(|l| l.owner == owner && l.callback.raw() == callback);
}

/// The object at `owner` goes away.
pub fn forget(owner: usize) {
    remove(|l| l.owner == owner);
}

/// The thread that waits for what others change, until it is cancelled or
/// the kernel does not answer.
unsafe extern "system" fn watch(control: *mut c_void) -> u32 {
    // SAFETY: the reference `start_watching` made for this thread.
    let control = unsafe { Arc::from_raw(control as *const Control) };
    let is_ours = |st: &State| st.events.watcher.as_ref().is_some_and(|w| Arc::ptr_eq(w, &control));
    loop {
        let looked = {
            let mut st = STATE.lock();
            // Another thread may watch by now, for those who came later.
            if !is_ours(&st) {
                return 0;
            }
            st.look()
        };
        if looked.and_then(|serial| control.wait(serial, u32::MAX)).is_err() {
            let mut st = STATE.lock();
            if is_ours(&st) {
                st.events.watcher = None;
            }
            return 0;
        }
    }
}

/// The thread that calls the callbacks.
unsafe extern "system" fn deliver(_: *mut c_void) -> u32 {
    while let Some((callback, what)) = next() {
        call(&callback, &what);
    }
    0
}

/// The next in the queue whose listener is still registered; None ends the
/// thread. The call before has returned, and let go of its callback.
fn next() -> Option<(Arc<Theirs>, What)> {
    let mut st = STATE.lock();
    if st.events.calling.take().is_some() {
        CALLED.wake_all();
    }
    while let Some((number, what)) = st.events.queue.pop_front() {
        if let Some(l) = st.events.listeners.iter().find(|l| l.number == number) {
            let callback = l.callback.clone();
            if l.source == Source::Sessions {
                st.events.calling = Some(os::thread_id());
            }
            return Some((callback, what));
        }
    }
    st.events.delivering = false;
    None
}

// ------------------------------------------ the program's interfaces ----

#[repr(C)]
struct SessionEvents {
    base: Unknown,
    name: unsafe extern "system" fn(*mut c_void, *const u16, *const Guid) -> i32,
    icon: unsafe extern "system" fn(*mut c_void, *const u16, *const Guid) -> i32,
    volume: unsafe extern "system" fn(*mut c_void, f32, i32, *const Guid) -> i32,
    channels: unsafe extern "system" fn(*mut c_void, u32, *const f32, u32, *const Guid) -> i32,
    grouping: unsafe extern "system" fn(*mut c_void, *const Guid, *const Guid) -> i32,
    state: unsafe extern "system" fn(*mut c_void, i32) -> i32,
    /// Never called: OpOS's one mix format and its outputs do not go away
    /// under a session.
    disconnected: unsafe extern "system" fn(*mut c_void, i32) -> i32,
}

#[repr(C)]
struct SessionNotification {
    base: Unknown,
    created: unsafe extern "system" fn(*mut c_void, *mut c_void) -> i32,
}

#[repr(C)]
struct VolumeCallback {
    base: Unknown,
    notify: unsafe extern "system" fn(*mut c_void, *const VolumeData) -> i32,
}

/// AUDIO_VOLUME_NOTIFICATION_DATA with the mix's channels.
#[repr(C)]
struct VolumeData {
    context: Guid,
    muted: i32,
    /// Scalars, not factors (`endpoint.rs`).
    master: f32,
    count: u32,
    channels: [f32; CHANNELS as usize],
}

/// Calls a callback. What it returns does not matter to Windows either.
fn call(callback: &Theirs, what: &What) {
    let this = callback.raw();
    let with_zero = |text: &[u16]| -> Vec<u16> { text.iter().copied().chain([0]).collect() };
    // SAFETY: the callback is held, and is of the interface that belongs to
    // its source (`listen`), as `what` does; everything given lives for the
    // length of the call.
    unsafe {
        match what {
            What::Name(name, context) => (callback.table::<SessionEvents>().name)(this, with_zero(name).as_ptr(), context),
            What::Icon(icon, context) => (callback.table::<SessionEvents>().icon)(this, with_zero(icon).as_ptr(), context),
            What::Volume(l, context) => (callback.table::<SessionEvents>().volume)(this, l.volume, l.muted as i32, context),
            What::Channels(all, changed, context) => {
                (callback.table::<SessionEvents>().channels)(this, CHANNELS, all.as_ptr(), *changed, context)
            }
            What::Grouping(grouping, context) => (callback.table::<SessionEvents>().grouping)(this, grouping, context),
            What::State(state) => (callback.table::<SessionEvents>().state)(this, *state),
            What::Created(s) => {
                let control = session::new_control(s);
                let result = (callback.table::<SessionNotification>().created)(this, control);
                release(control);
                result
            }
            What::Master(l, context) => {
                let scalar = crate::endpoint::scalar(l.volume);
                let data = VolumeData { context: *context, muted: l.muted as i32, master: scalar, count: CHANNELS, channels: [scalar; CHANNELS as usize] };
                (callback.table::<VolumeCallback>().notify)(this, &data)
            }
        };
    }
}
