//! The multimedia timers: the clock (timeGetTime), its resolution
//! (timeBeginPeriod) and the events of timeSetEvent.
//!
//! OpOS's timers are always precise, so timeBeginPeriod only answers as
//! Windows does and counts the requests that timeEndPeriod takes back.
//!
//! At most 16 events are set at a time, as on Windows. One time-critical
//! thread, made for the first event, runs them all: it takes the event
//! that is due first, or arms its one high-resolution waitable timer for
//! it and sleeps. An event set meanwhile wakes it if it is due sooner.
//! A periodic event's next due time is its last one plus the period, in
//! units of 100 ns, whatever the time is by then: it does not drift, and
//! the periods missed during a long callback follow at once after it.
//!
//! An event's id is its slot in the low 4 bits and a number that counts
//! the events set above them, so an id comes back only after 2^28 events.
//! A one-shot event keeps its slot until its callback has returned.

use crate::sys::*;
use core::ptr::null;

const TIMERR_NOCANDO: u32 = 97;
const TIMERR_STRUCT: u32 = 129;

const PERIOD_MIN: u32 = 1;
const PERIOD_MAX: u32 = 1_000_000;

// ----------------------------------------------------------- clock ----

/// Milliseconds since the start of the system, as GetTickCount has them.
#[unsafe(no_mangle)]
pub extern "system" fn timeGetTime() -> u32 {
    (now() / 10_000) as u32
}

/// MMTIME: the kind of time and a union of 8 bytes, of which milliseconds
/// take the first 4.
#[repr(C)]
pub struct MmTime {
    kind: u32,
    ms: u32,
    rest: u32,
}

const TIME_MS: u32 = 1;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn timeGetSystemTime(time: *mut MmTime, size: u32) -> u32 {
    if time.is_null() || (size as usize) < size_of::<MmTime>() {
        return TIMERR_STRUCT;
    }
    // SAFETY: the caller's structure of at least `size` bytes; it may lie
    // at any address. Windows leaves the rest of the union alone.
    unsafe {
        (&raw mut (*time).kind).write_unaligned(TIME_MS);
        (&raw mut (*time).ms).write_unaligned(timeGetTime());
    }
    0
}

/// TIMECAPS: the shortest and longest period, in milliseconds.
#[repr(C)]
pub struct TimeCaps {
    min: u32,
    max: u32,
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn timeGetDevCaps(caps: *mut TimeCaps, size: u32) -> u32 {
    if caps.is_null() || (size as usize) < size_of::<TimeCaps>() {
        return TIMERR_NOCANDO;
    }
    // SAFETY: the caller's structure of at least `size` bytes.
    unsafe { caps.write_unaligned(TimeCaps { min: PERIOD_MIN, max: PERIOD_MAX }) };
    0
}

// ------------------------------------------------------ resolution ----

/// Windows's clock ticks every 15.625 ms by itself: longer periods ask for
/// nothing, always succeed and are not counted.
const COUNTED: usize = 16;

/// The timeBeginPeriod calls not yet taken back, by period.
static PERIODS: Lock<[u16; COUNTED]> = Lock::new([0; COUNTED]);

/// Adds a request for `period`, or takes one back.
fn change_period(period: u32, step: impl FnOnce(u16) -> Option<u16>) -> u32 {
    if period < PERIOD_MIN {
        return TIMERR_NOCANDO;
    }
    let mut periods = PERIODS.lock();
    let Some(count) = periods.get_mut(period as usize) else { return 0 };
    match step(*count) {
        Some(n) => {
            *count = n;
            0
        }
        None => TIMERR_NOCANDO,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn timeBeginPeriod(period: u32) -> u32 {
    change_period(period, |n| n.checked_add(1))
}

#[unsafe(no_mangle)]
pub extern "system" fn timeEndPeriod(period: u32) -> u32 {
    change_period(period, |n| n.checked_sub(1))
}

// ---------------------------------------------------------- events ----

pub const TIME_PERIODIC: u32 = 0x0001;
const TIME_CALLBACK_EVENT_SET: u32 = 0x0010;
const TIME_CALLBACK_EVENT_PULSE: u32 = 0x0020;
const TIME_KILL_SYNCHRONOUS: u32 = 0x0100;
/// The bits that say what to do; TIME_CALLBACK_FUNCTION is 0. Windows
/// accepts all their values and does nothing for those without a name.
const TIME_CALLBACK_KIND: u32 = 0x00F0;
const TIME_FLAGS: u32 = TIME_PERIODIC | TIME_CALLBACK_KIND | TIME_KILL_SYNCHRONOUS;

/// A LPTIMECALLBACK: the event's id, a message (0), the program's value
/// and two reserved ones (0).
type TimeProc = unsafe extern "system" fn(u32, u32, usize, usize, usize);

const SLOTS: usize = 16;
/// The last number an id can have above its slot.
const LAST_NUMBER: u32 = u32::MAX / SLOTS as u32;
/// A due time that does not come.
const NEVER: u64 = u64::MAX;

#[derive(Clone, Copy)]
struct Event {
    id: u32,
    flags: u32,
    /// When it is due, in units of 100 ns as `now` has them.
    due: u64,
    /// NEVER for a one-shot event, which is then never due again.
    period: u64,
    /// A TimeProc, or the handle of an event object.
    target: usize,
    user: usize,
}

struct Timers {
    events: [Option<Event>; SLOTS],
    /// The number in the last id given out.
    number: u32,
    /// The id of the event whose callback runs now, or 0.
    running: u32,
    /// The timer thread's id; 0: it has not been made.
    thread: u32,
    /// An event object that makes the timer thread look again.
    wake: usize,
    /// The waitable timer it sleeps on.
    timer: usize,
    /// What it sleeps until; 0 while it is awake and will look by itself.
    sleeps_until: u64,
}

static TIMERS: Lock<Timers> = Lock::new(Timers {
    events: [None; SLOTS],
    number: 0,
    running: 0,
    thread: 0,
    wake: 0,
    timer: 0,
    sleeps_until: 0,
});

impl Timers {
    /// Makes the timer thread and what it waits for, if they are missing.
    fn start(&mut self) -> bool {
        const HIGH_RESOLUTION: u32 = 2; // CREATE_WAITABLE_TIMER_
        const TIMER_ACCESS: u32 = 0x0010_0002; // SYNCHRONIZE, TIMER_MODIFY_STATE
        if self.thread != 0 {
            return true;
        }
        // SAFETY: plain calls with valid out pointers; the handles closed
        // are our own.
        unsafe {
            self.wake = CreateEventW(0, 0, 0, null());
            self.timer = CreateWaitableTimerExW(0, null(), HIGH_RESOLUTION, TIMER_ACCESS);
            if self.wake != 0 && self.timer != 0 {
                let thread = CreateThread(0, 0, run, 0, 0, &mut self.thread);
                if thread != 0 {
                    CloseHandle(thread);
                    return true;
                }
            }
            for h in [self.wake, self.timer] {
                if h != 0 {
                    CloseHandle(h);
                }
            }
        }
        self.thread = 0;
        false
    }

    /// The slot of the event with this id.
    fn find(&mut self, id: u32) -> Option<&mut Option<Event>> {
        self.events.get_mut(id as usize % SLOTS).filter(|slot| slot.is_some_and(|e| e.id == id))
    }

    /// The event to run now, moved on to its next due time; else when to
    /// look again.
    fn take_due(&mut self, now: u64) -> Result<Event, u64> {
        let first = self.events.iter_mut().flatten().min_by_key(|e| (e.due, e.id / SLOTS as u32));
        let Some(event) = first else { return Err(NEVER) };
        if event.due > now {
            return Err(event.due);
        }
        let taken = *event;
        event.due = event.due.saturating_add(event.period);
        self.running = taken.id;
        Ok(taken)
    }

    /// The callback of `event` has returned.
    fn finish(&mut self, event: Event) {
        self.running = 0;
        if event.period == NEVER
            && let Some(slot) = self.find(event.id)
        {
            *slot = None;
        }
    }
}

/// The timer thread.
unsafe extern "system" fn run(_: usize) -> u32 {
    const PIN_FROM_ADDRESS: u32 = 1 | 4; // GET_MODULE_HANDLE_EX_FLAG_
    let mut module = 0;
    // SAFETY: this thread's own pseudo handle; an address in winmm and a
    // valid out pointer. This thread never ends, so FreeLibrary must not
    // unmap its code.
    unsafe {
        SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL);
        GetModuleHandleExW(PIN_FROM_ADDRESS, run as ThreadProc as *const u16, &mut module);
    }
    loop {
        let mut timers = TIMERS.lock();
        let now = now();
        let next = timers.take_due(now);
        match next {
            Ok(event) => {
                timers.sleeps_until = 0;
                drop(timers);
                // SAFETY: the program set this event.
                unsafe { call(event) };
                TIMERS.lock().finish(event);
            }
            Err(due) => {
                timers.sleeps_until = due;
                let handles = [timers.wake, timers.timer];
                drop(timers);
                // SAFETY: our own two handles. A timer still armed for an
                // event that was killed only makes the loop look again.
                unsafe {
                    if due != NEVER {
                        let relative = -((due - now) as i64);
                        SetWaitableTimer(handles[1], &relative, 0, 0, 0, 0);
                    }
                    WaitForMultipleObjects(2, handles.as_ptr(), 0, INFINITE);
                }
            }
        }
    }
}

/// Does what an event is for.
///
/// # Safety
/// The event's target is what its flags say, by the program's promise.
unsafe fn call(event: Event) {
    // SAFETY: a handle is checked by the kernel; a function is the
    // program's TimeProc.
    unsafe {
        match event.flags & TIME_CALLBACK_KIND {
            0 if event.target != 0 => {
                let f: TimeProc = core::mem::transmute(event.target);
                f(event.id, 0, event.user, 0, 0);
            }
            TIME_CALLBACK_EVENT_SET => {
                SetEvent(event.target);
            }
            TIME_CALLBACK_EVENT_PULSE => {
                PulseEvent(event.target);
            }
            _ => {}
        }
    }
}

/// Sets an event `delay` ms from now, and each `delay` ms with
/// TIME_PERIODIC. The resolution asked for is always met. Returns its id;
/// 0 for a bad delay or flag, or when 16 events are set.
#[unsafe(no_mangle)]
pub extern "system" fn timeSetEvent(delay: u32, _resolution: u32, target: usize, user: usize, flags: u32) -> u32 {
    let from = now();
    if !(PERIOD_MIN..=PERIOD_MAX).contains(&delay) || flags & !TIME_FLAGS != 0 {
        return 0;
    }
    let mut timers = TIMERS.lock();
    if !timers.start() {
        return 0;
    }
    let Some(slot) = timers.events.iter().position(Option::is_none) else { return 0 };
    timers.number = timers.number % LAST_NUMBER + 1;
    let id = timers.number * SLOTS as u32 + slot as u32;
    let ticks = u64::from(delay) * 10_000;
    let due = from + ticks;
    let period = if flags & TIME_PERIODIC != 0 { ticks } else { NEVER };
    timers.events[slot] = Some(Event { id, flags, due, period, target, user });
    if due < timers.sleeps_until {
        // SAFETY: our own event object.
        unsafe { SetEvent(timers.wake) };
    }
    id
}

/// Takes an event back. With TIME_KILL_SYNCHRONOUS its callback has ended
/// when this returns, unless it is the timer thread that asks (from a
/// callback, perhaps this one), which cannot wait for itself.
#[unsafe(no_mangle)]
pub extern "system" fn timeKillEvent(id: u32) -> u32 {
    let mut timers = TIMERS.lock();
    // To Windows a free slot is one with the id 0, so once there has been
    // an event, killing the id 0 succeeds while slot 0 is free.
    if id == 0 && timers.thread != 0 && timers.events[0].is_none() {
        return 0;
    }
    let Some(event) = timers.find(id).and_then(Option::take) else { return TIMERR_NOCANDO };
    // SAFETY: a plain call.
    if event.flags & TIME_KILL_SYNCHRONOUS != 0 && timers.thread != unsafe { GetCurrentThreadId() } {
        // The event is gone, so its callback cannot start again.
        while timers.running == id {
            drop(timers);
            // SAFETY: a plain call.
            unsafe { Sleep(1) };
            timers = TIMERS.lock();
        }
    }
    0
}
