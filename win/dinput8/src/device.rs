//! A device as the program has set it up: data format, properties,
//! cooperative level, whether it is acquired, its values and its buffered
//! changes. `face.rs` is the COM object in front of it, `source.rs` what
//! stands behind.
//!
//! Values are kept as the device gives them and turned into the program's
//! terms (`shown`) when they are read or become events. A relative axis
//! holds the sum of its motion; a program that wants motion gets the
//! difference to the last GetDeviceState, as for an absolute axis.

use crate::abi::*;
use crate::effect::{self, Effects};
use crate::source::{Motors, Source};
use crate::sync::{Guard, Lock};
use crate::worker::{self, Which};
use crate::sys;
use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU32, Ordering};
use opos_dinput::axis::{self, Axis};
use opos_dinput::buffer::{Buffer, Event};
use opos_dinput::format::{DIDF_RELAXIS, Format, Wanted};
use opos_dinput::object::{INSTANCE, Object, RELAXIS};

/// The number of the last change of any device, whether a program asked
/// for it or not: changes that came together have the same.
static SEQUENCE: AtomicU32 = AtomicU32::new(0);

pub fn next_sequence() -> u32 {
    SEQUENCE.fetch_add(1, Ordering::Relaxed).wrapping_add(1)
}

/// APPDATA before the program sets it.
const NO_APP_DATA: usize = usize::MAX;

#[derive(Clone, Copy, PartialEq)]
enum Status {
    Idle,
    /// Being acquired: what happens until its first values are known is no
    /// change of theirs.
    Starting,
    Acquired,
    /// Taken away (the window is no longer in front, the controller is
    /// gone): every call says so until the program acquires it again or
    /// gives it up.
    Lost,
}

pub struct State {
    status: Status,
    /// It is not acquired any more, but a thread still gives it up: see
    /// `settled`.
    ending: bool,
    window: usize,
    level: u32,
    format: Option<Format>,
    /// DIPROP_AXISMODE.
    pub relative: bool,
    pub buffer: Buffer,
    event: usize,
    pub gain: u32,
    pub autocenter: bool,
    /// For each object:
    pub axes: Vec<Axis>,
    pub app_data: Vec<usize>,
    values: Vec<i32>,
    /// An axis's value at the last GetDeviceState, for a program that wants
    /// motion.
    before: Vec<i32>,
}

pub struct Shared {
    pub source: Arc<dyn Source>,
    state: Lock<State>,
    pub effects: Effects,
}

impl State {
    pub fn acquired(&self) -> bool {
        self.status == Status::Acquired
    }

    pub fn has_format(&self) -> bool {
        self.format.is_some()
    }

    /// What the program sees of an object's value.
    fn shown(&self, objects: &[Object], i: usize, value: i32) -> u32 {
        let o = &objects[i];
        if o.is_button() {
            if value != 0 { 0x80 } else { 0 }
        } else if o.is_pov() {
            axis::pov(value, o.logical)
        } else if o.kind & RELAXIS != 0 {
            value as u32
        } else {
            self.axes[i].cook(value) as u32
        }
    }

    /// Whether the window may have a foreground device's input.
    fn in_front(&self) -> bool {
        // SAFETY: plain calls.
        self.level & DISCL_FOREGROUND == 0 || unsafe { sys::IsWindow(self.window) != 0 && sys::GetForegroundWindow() == self.window }
    }

    /// Adds the change of object `i` to the buffer. False: the program did
    /// not ask for the object.
    fn note(&mut self, i: usize, data: u32, time: u32, sequence: u32) -> bool {
        let Some(offset) = self.format.as_ref().and_then(|f| f.offset(i)) else { return false };
        self.buffer.push(Event { offset, data, time, sequence, app_data: self.app_data[i] });
        true
    }

    fn signal(&self) {
        if self.event != 0 {
            // SAFETY: an event of the program's; a closed one only fails.
            unsafe { sys::SetEvent(self.event) };
        }
    }
}

impl Shared {
    pub fn new(source: Arc<dyn Source>) -> Arc<Shared> {
        let objects = source.objects();
        let n = objects.len();
        let state = State {
            status: Status::Idle,
            ending: false,
            window: 0,
            level: DISCL_NONEXCLUSIVE | DISCL_BACKGROUND,
            format: None,
            relative: false,
            buffer: Buffer::default(),
            event: 0,
            gain: 10_000,
            autocenter: true,
            axes: objects.iter().map(|o| Axis::new(o.logical)).collect(),
            app_data: vec![NO_APP_DATA; n],
            values: vec![0; n],
            before: vec![0; n],
        };
        Arc::new(Shared { source, state: Lock::new(state), effects: Effects::new() })
    }

    pub fn state(&self) -> Guard<'_, State> {
        self.state.lock()
    }

    pub fn objects(&self) -> &[Object] {
        self.source.objects()
    }

    pub fn motors(&self) -> Option<Arc<dyn Motors>> {
        self.source.motors()
    }

    pub fn ff_gain(&self) -> u32 {
        self.state().gain
    }

    pub fn exclusive_acquired(&self) -> bool {
        let state = self.state();
        state.acquired() && state.level & DISCL_EXCLUSIVE != 0
    }

    /// DISCL_NOWINKEY and DISCL_EXCLUSIVE of an acquired device.
    pub fn level(&self) -> u32 {
        self.state().level
    }

    /// The window of SetCooperativeLevel.
    pub fn window(&self) -> usize {
        self.state().window
    }

    /// The object at an offset of the program's format, or with a type and
    /// instance.
    pub fn find_object(&self, how: u32, object: u32) -> Option<usize> {
        match how {
            DIPH_BYOFFSET => self.state().format.as_ref()?.at(object),
            DIPH_BYID => {
                let id = INSTANCE | 0xFF;
                self.objects().iter().position(|o| (o.kind ^ object) & id == 0)
            }
            _ => None,
        }
    }

    /// Where the program's format has object `index`.
    pub fn object_offset(&self, index: usize) -> Option<u32> {
        self.state().format.as_ref()?.offset(index)
    }

    // ------------------------------------------------------- set up ----

    pub fn set_format(&self, flags: u32, size: u32, wanted: &[Wanted]) -> i32 {
        let mut state = self.state();
        let Some(format) = Format::new(self.objects(), flags, size, wanted) else { return DIERR_INVALIDPARAM };
        state.format = Some(format);
        state.relative = flags & DIDF_RELAXIS != 0;
        state.app_data.fill(NO_APP_DATA);
        S_OK
    }

    pub fn set_level(&self, window: usize, level: u32) -> i32 {
        let one_of = |a, b| (level & a != 0) != (level & b != 0);
        let known = DISCL_EXCLUSIVE | DISCL_NONEXCLUSIVE | DISCL_FOREGROUND | DISCL_BACKGROUND | DISCL_NOWINKEY;
        if level & !known != 0 || !one_of(DISCL_EXCLUSIVE, DISCL_NONEXCLUSIVE) || !one_of(DISCL_FOREGROUND, DISCL_BACKGROUND) {
            return DIERR_INVALIDPARAM;
        }
        // Only a background device that shares needs no window; a child
        // window will not do.
        let shares = level & (DISCL_NONEXCLUSIVE | DISCL_BACKGROUND) == DISCL_NONEXCLUSIVE | DISCL_BACKGROUND;
        // SAFETY: plain calls with any value.
        let top_level = || unsafe { window == sys::GetDesktopWindow() || sys::IsWindow(window) != 0 && sys::GetAncestor(window, sys::GA_ROOT) == window };
        if !(window == 0 && shares) && !top_level() {
            return E_HANDLE;
        }
        // A controller may be taken in the background: its motors need an
        // exclusive device. Windows refuses it for the mouse and keyboard.
        if level & DISCL_EXCLUSIVE != 0 && level & DISCL_BACKGROUND != 0 && self.source.system().is_some() {
            return E_NOTIMPL;
        }
        // Nor does a keyboard in the background keep the Windows key away.
        if level & DISCL_NOWINKEY != 0 && level & DISCL_BACKGROUND != 0 && self.source.system() == Some(Which::Keyboard) {
            return E_NOTIMPL;
        }
        let mut state = self.settled();
        if state.acquired() {
            return DIERR_ACQUIRED;
        }
        (state.window, state.level) = (window, level);
        S_OK
    }

    /// 0 takes the event away.
    pub fn set_event(&self, event: usize) -> i32 {
        let mut state = self.state();
        if state.acquired() {
            return DIERR_ACQUIRED;
        }
        if event != 0 && state.event != 0 {
            return DIERR_OTHERAPPHASPRIO; // DIERR_HANDLEEXISTS
        }
        if event != 0 && !sys::is_event(event) {
            return E_HANDLE;
        }
        state.event = event;
        S_OK
    }

    // ------------------------------------------------------ acquire ----

    /// The state when no other thread is just giving the device up: what is
    /// acquired or changed in between it would take away again. (A thread
    /// that does so waits for no other but DirectInput's, which never comes
    /// here.)
    fn settled(&self) -> Guard<'_, State> {
        loop {
            let state = self.state();
            if !state.ending {
                return state;
            }
            drop(state);
            // SAFETY: a plain call.
            unsafe { sys::Sleep(1) };
        }
    }

    /// The last part of giving the device up, after `ending` was set.
    fn release(self: &Arc<Self>) {
        self.source.release(self);
        self.state().ending = false;
    }

    pub fn acquire(self: &Arc<Self>) -> i32 {
        let watch = {
            let mut state = self.settled();
            if state.acquired() || state.status == Status::Starting {
                return DI_NOEFFECT;
            }
            // (A lost one is not even lost any more when this fails.)
            state.status = Status::Idle;
            if state.format.is_none() {
                return DIERR_INVALIDPARAM;
            }
            if !state.in_front() {
                return DIERR_OTHERAPPHASPRIO;
            }
            state.status = Status::Starting;
            state.buffer.size() != 0 || state.event != 0
        };
        let begun = self.source.acquire(self, watch);
        // What is pressed already is no change, but it shows. The lock keeps
        // a release that comes right now behind this.
        let mut state = self.state();
        let held = || {
            let mut values = self.source.held();
            // The mouse's place goes on from where it was.
            if !state.relative {
                let axes = self.objects().iter().enumerate().filter(|(_, o)| o.kind & RELAXIS != 0);
                axes.for_each(|(i, _)| values[i] = state.values[i]);
            }
            values
        };
        match begun.map(|first| first.unwrap_or_else(held)) {
            Ok(values) => {
                state.status = Status::Acquired;
                state.before.copy_from_slice(&values);
                state.values = values;
                S_OK
            }
            Err(e) => {
                (state.status, state.ending) = (Status::Idle, true);
                drop(state);
                self.release();
                e
            }
        }
    }

    pub fn unacquire(self: &Arc<Self>) -> i32 {
        {
            let mut state = self.state();
            let acquired = state.acquired();
            state.status = Status::Idle;
            if !acquired {
                return DI_NOEFFECT;
            }
            state.ending = true;
        }
        effect::stop_all(self);
        self.release();
        S_OK
    }

    /// The device is gone or belongs to another window now. The program's
    /// event says so, once the device can be acquired again.
    pub fn lost(self: &Arc<Self>) {
        {
            // Two threads may notice it: only one of them tells the program.
            let mut state = self.state();
            if !state.acquired() {
                return;
            }
            (state.status, state.ending) = (Status::Lost, true);
        }
        effect::stop_all(self);
        self.release();
        self.state().signal();
    }

    /// Loses the device if its window is not in front any more.
    pub fn check_front(self: &Arc<Self>) {
        if !self.state().in_front() {
            self.lost();
        }
    }

    /// Whether the device may be read, with its newest values taken in.
    fn ready(self: &Arc<Self>) -> Result<(), i32> {
        if self.state().acquired() && !self.state().in_front() {
            self.lost();
            // The others of this window may not be asked before it comes
            // back.
            worker::check_front();
        }
        let status = self.state().status;
        match status {
            Status::Idle | Status::Starting => return Err(DIERR_NOTACQUIRED),
            Status::Lost => {}
            Status::Acquired => match self.source.read() {
                None => return Ok(()),
                Some(Ok((time, values))) => {
                    self.feed(time, &values);
                    return Ok(());
                }
                Some(Err(_)) => self.lost(),
            },
        }
        worker::show_cursor();
        Err(DIERR_INPUTLOST)
    }

    // ------------------------------------------------------ reading ----

    pub fn poll(self: &Arc<Self>) -> i32 {
        self.ready().err().unwrap_or(DI_NOEFFECT)
    }

    /// GetDeviceState into `size` bytes at `out`.
    ///
    /// # Safety
    /// `out` is valid for `size` bytes.
    pub unsafe fn read(self: &Arc<Self>, size: u32, out: *mut u8) -> i32 {
        if let Err(e) = self.ready() {
            return e;
        }
        let objects = self.objects();
        let mut state = self.state();
        let state = &mut *state;
        let Some(format) = state.format.as_ref().filter(|f| f.size == size) else { return DIERR_INVALIDPARAM };
        // SAFETY: the caller's contract.
        let out = unsafe { core::slice::from_raw_parts_mut(out, size as usize) };
        let moved = |i: usize| state.relative && objects[i].is_axis();
        let shown = |i: usize| {
            let now = state.shown(objects, i, state.values[i]);
            if moved(i) { now.wrapping_sub(state.shown(objects, i, state.before[i])) } else { now }
        };
        format.write(objects, shown, out);
        state.before.copy_from_slice(&state.values);
        S_OK
    }

    /// GetDeviceData: up to `count` changes, given to `each`.
    pub fn data(self: &Arc<Self>, count: u32, peek: bool, each: impl FnMut(usize, &Event)) -> Result<(u32, bool), i32> {
        if self.state().buffer.size() == 0 {
            return Err(DIERR_NOTBUFFERED);
        }
        self.ready()?;
        Ok(self.state().buffer.read(count, peek, each))
    }

    // ------------------------------------------------- what happens ----

    /// All values of a device that is asked, one report: what differs from
    /// the last ones has happened at `time`.
    pub fn feed(&self, time: u32, values: &[i32]) {
        let objects = self.objects();
        let mut state = self.state();
        if !state.acquired() || values == state.values {
            return;
        }
        let sequence = next_sequence();
        let mut any = false;
        for (i, &value) in values.iter().enumerate() {
            let (old, new) = (state.shown(objects, i, state.values[i]), state.shown(objects, i, value));
            if old != new {
                let data = if state.relative && objects[i].is_axis() { new.wrapping_sub(old) } else { new };
                any |= state.note(i, data, time, sequence);
            }
        }
        state.values.copy_from_slice(values);
        if any {
            state.signal();
        }
    }

    /// What came together from the keyboard or mouse: an object with its
    /// button's new value or its axis's motion.
    pub fn change(self: &Arc<Self>, time: u32, sequence: u32, changes: &[(usize, i32)]) {
        self.check_front();
        let objects = self.objects();
        let mut state = self.state();
        if !state.acquired() {
            return;
        }
        let mut any = false;
        for &(i, value) in changes {
            let axis = objects[i].is_axis();
            // A key that repeats while it is held is no change.
            if value == if axis { 0 } else { state.values[i] } {
                continue;
            }
            state.values[i] = if axis { state.values[i].wrapping_add(value) } else { value };
            let new = if axis && state.relative { value } else { state.values[i] };
            let data = state.shown(objects, i, new);
            any |= state.note(i, data, time, sequence);
        }
        if any {
            state.signal();
        }
    }
}
