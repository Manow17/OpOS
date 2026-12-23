//! waveOut: each open device is a stream of `opos-audioclient` and a
//! thread that copies the queued headers into its ring, and marks each
//! done once its last frame has been heard.
//!
//! There is one device, 0, and the mapper, which plays on it: the mixer
//! chooses the output. What Windows answers is compared by `mmwave.c`,
//! `mmwavecb.c`, `mmwaveerr.c` and `mmwavefmt.c`. Unlike there, every
//! function may be called from a callback (Windows allows waveOutWrite
//! only and hangs in others).

mod format;
mod output;

pub use format::stream_format;
pub use output::{Event, Playing};

use crate::absent::DriverCallback;
use crate::errors::{self, *};
use crate::sys::{self, Lock};
use alloc::collections::VecDeque;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use opos_winabi::audio::StreamFormat;
use output::{Output, UNIT};

const WAVE_MAPPER: u32 = u32::MAX;

// waveOutOpen's flags.
const WAVE_FORMAT_QUERY: u32 = 1;
const WAVE_MAPPED: u32 = 4;
const WAVE_FORMAT_DIRECT: u32 = 8;
const WAVE_MAPPED_DEFAULT_COMMUNICATION_DEVICE: u32 = 0x10;
const CALLBACK_TYPES: u32 = 0x7_0000;
const CALLBACK_WINDOW: u32 = 0x1_0000;

// What a device tells its program (also as window messages).
const WOM_OPEN: u32 = 0x3BB;
const WOM_CLOSE: u32 = 0x3BC;
const WOM_DONE: u32 = 0x3BD;

const WHDR_DONE: u32 = 1;
const WHDR_PREPARED: u32 = 2;
const WHDR_BEGINLOOP: u32 = 4;
const WHDR_ENDLOOP: u32 = 8;
const WHDR_INQUEUE: u32 = 0x10;
const WHDR_VALID: u32 = 0x1F;

/// WAVEHDR (mmsystem.h packs its structures; this one has no gaps).
#[repr(C, packed)]
#[derive(Clone, Copy)]
pub struct WaveHdr {
    data: *const u8,
    bytes: u32,
    _recorded: u32,
    _user: usize,
    flags: u32,
    loops: u32,
    _next: usize,
    _reserved: usize,
}
const HEADER_BYTES: u32 = 48;
const _: () = assert!(size_of::<WaveHdr>() == HEADER_BYTES as usize);

/// MMTIME, as far as waveOutGetPosition writes it.
#[repr(C, packed)]
pub struct MmTime {
    kind: u32,
    value: u32,
    _rest: u32,
}
const TIME_SAMPLES: u32 = 2;
const TIME_BYTES: u32 = 4;

/// Playback rates are 16.16 fixed point and end up between these.
const SLOWEST: u32 = UNIT / 2;
const FASTEST: u32 = UNIT * 2;

/// A device that has nothing to play keeps its stream running this long,
/// so that a program that is a little late does not wait for a new start.
const LINGER: u64 = 10_000_000;

// ---------------------------------------------------------- the queue ----

/// A header between waveOutWrite and WOM_DONE. What it says is read once,
/// at waveOutWrite.
struct Queued {
    header: usize,
    data: usize,
    frames: u64,
    flags: u32,
    loops: u32,
    /// Its last frame's place in the ring, once `last`: no loop comes back
    /// to it.
    end: u64,
    last: bool,
}

struct Loop {
    /// The header it begins with, an index of `State::queue`.
    start: usize,
    /// How often its headers are still played, this time included.
    left: u32,
    /// Whether this time round had any frames: a loop of nothing ends.
    moved: bool,
}

/// From frame `ring` of the ring on, frame `source` of what the program
/// wrote and those after it are played at `rate`.
struct Segment {
    ring: u64,
    source: u64,
    rate: u32,
}

struct State {
    output: Output,
    format: StreamFormat,
    queue: VecDeque<Queued>,
    /// The header being copied, an index of `queue`, and whether there is
    /// no loop to begin at it any more.
    cursor: usize,
    entered: bool,
    /// The next frame of it (16.16 fixed point).
    at: u64,
    /// Frames of the headers copied before it.
    before: u64,
    looping: Option<Loop>,
    segments: VecDeque<Segment>,
    /// Headers to be given back by the worker, in order.
    finished: VecDeque<usize>,
    /// Whether waveOutReset waits for that.
    waiting: bool,
    paused: bool,
    idle_since: Option<u64>,
    closed: bool,
    thread: usize,
    volume: u32,
}

impl State {
    fn new(output: Output, format: StreamFormat) -> State {
        State {
            output,
            format,
            queue: VecDeque::new(),
            cursor: 0,
            entered: false,
            at: 0,
            before: 0,
            looping: None,
            segments: VecDeque::from([Segment { ring: 0, source: 0, rate: UNIT }]),
            finished: VecDeque::new(),
            waiting: false,
            paused: false,
            idle_since: None,
            closed: false,
            thread: 0,
            volume: u32::MAX,
        }
    }

    fn rate(&self) -> u32 {
        self.segments.back().map_or(UNIT, |s| s.rate)
    }

    /// The program's frames copied into the ring so far.
    fn copied(&self) -> u64 {
        self.before + self.queue.get(self.cursor).map_or(0, |q| q.frames.min(self.at >> 16))
    }

    /// The program's frames heard so far.
    fn position(&mut self) -> u64 {
        let heard = self.output.heard();
        let copied = self.copied();
        if heard >= self.output.written {
            return copied;
        }
        let i = self.segments.iter().rposition(|s| s.ring <= heard).unwrap_or(0);
        let Some(s) = self.segments.get(i) else {
            return copied;
        };
        let end = self.segments.get(i + 1).map_or(copied, |next| next.source);
        (s.source + ((heard.saturating_sub(s.ring) * u64::from(s.rate)) >> 16)).min(end)
    }

    fn set_rate(&mut self, rate: u32) {
        if rate == self.rate() {
            return;
        }
        let heard = self.output.heard();
        while self.segments.get(1).is_some_and(|next| next.ring <= heard) {
            self.segments.pop_front();
        }
        let next = Segment { ring: self.output.written, source: self.copied(), rate };
        self.segments.push_back(next);
    }

    /// No loop comes back to the headers from `start` up to the cursor.
    fn settle(&mut self, start: usize) {
        for q in self.queue.iter_mut().take(self.cursor).skip(start) {
            q.last = true;
        }
    }

    /// Copies headers into the ring until it is full or all are in.
    fn fill(&mut self) {
        let rate = self.rate();
        while let Some(q) = self.queue.get_mut(self.cursor) {
            if !self.entered {
                self.entered = true;
                // As on Windows, a loop begins inside another one only in
                // the last time round of that, which it ends.
                if q.flags & WHDR_BEGINLOOP != 0 && self.looping.as_ref().is_none_or(|l| l.left == 1) {
                    self.looping = Some(Loop { start: self.cursor, left: q.loops.max(1), moved: false });
                }
            }
            // SAFETY: the program keeps a queued header's data in place
            // until it is done; `frames` whole frames lie there.
            unsafe { self.output.put(q.data as *const u8, q.frames, &mut self.at, rate) };
            if self.at >> 16 < q.frames {
                return;
            }
            self.at -= q.frames << 16;
            self.before += q.frames;
            self.entered = false;
            q.end = self.output.written;
            q.last = self.looping.as_ref().is_none_or(|l| l.left == 1);
            let (frames, ends) = (q.frames, q.flags & WHDR_ENDLOOP != 0);
            self.cursor += 1;
            let Some(l) = &mut self.looping else {
                continue;
            };
            l.moved |= frames != 0;
            if !ends {
                continue;
            }
            if l.left > 1 && l.moved {
                l.left -= 1;
                l.moved = false;
                self.cursor = l.start;
                self.entered = true; // this loop goes on
            } else {
                let start = l.start;
                self.looping = None;
                self.settle(start);
            }
        }
    }

    /// The loop that plays now ends with this time round.
    fn break_loop(&mut self) {
        if let Some(l) = &mut self.looping {
            l.left = 1;
            let start = l.start;
            self.settle(start);
        }
    }

    /// Moves the headers that were heard to the end to `finished`.
    fn collect(&mut self) {
        let heard = self.output.heard();
        while self.cursor > 0 && self.queue.front().is_some_and(|q| q.last && q.end <= heard) {
            if let Some(q) = self.queue.pop_front() {
                self.finished.push_back(q.header);
            }
            self.cursor -= 1;
            if let Some(l) = &mut self.looping {
                l.start = l.start.saturating_sub(1);
            }
        }
    }

    /// What the worker does each time it wakes.
    fn step(&mut self) {
        self.fill();
        self.collect();
        if !self.queue.is_empty() {
            self.idle_since = None;
            if !self.paused {
                self.output.start();
            }
        } else if self.output.running() {
            let now = sys::now();
            if now.saturating_sub(*self.idle_since.get_or_insert(now)) > LINGER {
                self.idle_since = None;
                self.output.stop();
            }
        }
    }

    /// Gives every header back; positions begin at 0, not paused.
    fn reset(&mut self) {
        let rate = self.rate();
        self.output.reset();
        self.finished.extend(self.queue.drain(..).map(|q| q.header));
        self.cursor = 0;
        self.entered = false;
        self.at = 0;
        self.before = 0;
        self.looping = None;
        self.segments.clear();
        self.segments.push_back(Segment { ring: 0, source: 0, rate });
        self.paused = false;
        self.idle_since = None;
    }

    fn set_volume(&mut self, volume: u32) {
        if volume != self.volume {
            self.volume = volume;
            let channels = format::channel_volumes(volume, &self.format);
            self.output.set_volume(channels.get(..self.format.channels as usize).unwrap_or(&channels));
        }
    }
}

// --------------------------------------------------------- the device ----

/// Whom to tell what happens (waveOutOpen's callback).
struct Notify {
    kind: u32,
    target: usize,
    instance: usize,
}

struct Device {
    handle: usize,
    id: u32,
    notify: Notify,
    /// The worker's thread id.
    worker: AtomicU32,
    /// Set when `finished` was seen empty while waveOutReset waited.
    drained: Event,
    state: Lock<State>,
}

/// The open devices.
static DEVICES: Lock<Vec<Arc<Device>>> = Lock::new(Vec::new());

/// The next handle: never a device id, and never used twice.
static NEXT_HANDLE: AtomicUsize = AtomicUsize::new(0x57_0010);

/// waveOutSetVolume's value for the device: what new handles begin with.
static VOLUME: AtomicU32 = AtomicU32::new(u32::MAX);

fn device(handle: usize) -> Option<Arc<Device>> {
    DEVICES.lock().iter().find(|d| d.handle == handle).cloned()
}

impl Device {
    fn tell(&self, message: u32, header: usize) {
        let Notify { kind, target, instance } = self.notify;
        // (A full message queue or a window that is gone loses messages, as
        // on Windows.) DriverCallback's kinds are waveOutOpen's, moved down.
        // SAFETY: the program's callback, of the kind it said.
        unsafe { DriverCallback(target, kind >> 16, self.handle, message, instance, header, 0) };
    }

    /// Gives the finished headers back to the program, in order.
    fn deliver(&self) {
        loop {
            let next = {
                let mut state = self.state.lock();
                let next = state.finished.pop_front();
                if next.is_none() && core::mem::take(&mut state.waiting) {
                    self.drained.set();
                }
                next
            };
            let Some(header) = next else {
                return;
            };
            let p = header as *mut WaveHdr;
            // SAFETY: a queued header stays in place until it is done. The
            // program may free it as soon as WHDR_DONE is set.
            unsafe { (*p).flags = (*p).flags & !WHDR_INQUEUE | WHDR_DONE };
            self.tell(WOM_DONE, header);
        }
    }

    /// Whether the caller is this device's worker, in a callback.
    fn on_worker(&self) -> bool {
        // SAFETY: no arguments.
        self.worker.load(Ordering::Acquire) == unsafe { sys::GetCurrentThreadId() }
    }

    fn wake(&self) {
        self.state.lock().output.event.set();
    }
}

/// The thread of an open device.
unsafe extern "system" fn work(parameter: usize) -> u32 {
    // SAFETY: the count `open` gave to this thread.
    let device = unsafe { Arc::from_raw(parameter as *const Device) };
    // SAFETY: this thread's own pseudo handle.
    unsafe {
        device.worker.store(sys::GetCurrentThreadId(), Ordering::Release);
        sys::SetThreadPriority(sys::GetCurrentThread(), sys::THREAD_PRIORITY_TIME_CRITICAL);
    }
    loop {
        let (event, patience) = {
            let mut state = device.state.lock();
            if state.closed {
                break;
            }
            state.step();
            (state.output.event.handle(), state.output.patience())
        };
        device.deliver();
        // SAFETY: the output's event, which lives as long as the device.
        if unsafe { sys::WaitForSingleObject(event, patience) } == sys::WAIT_TIMEOUT {
            device.state.lock().output.check();
        }
    }
    device.drained.set();
    0
}

/// Opens a device in `format`; the MMRESULT if it cannot be.
fn open(id: u32, format: StreamFormat, notify: Notify) -> Result<Arc<Device>, u32> {
    const STATUS_NO_MEMORY: i32 = 0xC000_0017u32 as i32;
    let output = Output::open(&format).map_err(|status| if status == STATUS_NO_MEMORY { MMSYSERR_NOMEM } else { MMSYSERR_NOTENABLED })?;
    let mut state = State::new(output, format);
    state.set_volume(VOLUME.load(Ordering::Relaxed));
    let device = Arc::new(Device {
        handle: NEXT_HANDLE.fetch_add(0x10, Ordering::Relaxed),
        id,
        notify,
        worker: AtomicU32::new(0),
        drained: Event::new(true).ok_or(MMSYSERR_NOMEM)?,
        state: Lock::new(state),
    });
    let parameter = Arc::into_raw(device.clone()) as usize;
    // SAFETY: `work` takes the count passed to it.
    let thread = unsafe { sys::CreateThread(0, 0, work, parameter, 0, core::ptr::null_mut()) };
    if thread == 0 {
        // SAFETY: no thread took the count.
        drop(unsafe { Arc::from_raw(parameter as *const Device) });
        return Err(MMSYSERR_NOMEM);
    }
    device.state.lock().thread = thread;
    DEVICES.lock().push(device.clone());
    Ok(device)
}

// --------------------------------------------------- open and close ----

#[unsafe(no_mangle)]
pub extern "system" fn waveOutGetNumDevs() -> u32 {
    1 // the mixer always has an output, if only one that nobody hears
}

/// waveOutOpen(out handle, device, format, callback, instance, flags).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn waveOutOpen(out: *mut usize, id: u32, format: *const u8, callback: usize, instance: usize, flags: u32) -> u32 {
    let query = flags & WAVE_FORMAT_QUERY != 0;
    if format.is_null() || (out.is_null() && !query) {
        return MMSYSERR_INVALPARAM;
    }
    let kind = flags & CALLBACK_TYPES;
    if kind == CALLBACK_WINDOW && callback != 0 && !sys::is_window(callback) {
        return MMSYSERR_INVALPARAM;
    }
    let mapper = id == WAVE_MAPPER;
    let not_for_it = if mapper { WAVE_MAPPED } else { WAVE_MAPPED_DEFAULT_COMMUNICATION_DEVICE };
    if flags & not_for_it != 0 {
        return MMSYSERR_INVALFLAG;
    }
    // From here on a failed open leaves no handle behind.
    let fail = |error| {
        if !query {
            // SAFETY: the caller's pointer, not null.
            unsafe { out.write_unaligned(0) };
        }
        error
    };
    if id != 0 && !mapper {
        return fail(MMSYSERR_BADDEVICEID);
    }
    // SAFETY: the caller's format, as long as its tag and cbSize say.
    let (bytes, len) = unsafe { format::read(format) };
    // The mapper looks for a way to convert what the device refuses, and
    // finds none: one error for all, unless it was told not to look.
    let converting = (mapper || flags & WAVE_MAPPED != 0) && flags & WAVE_FORMAT_DIRECT == 0;
    let format = match format::judge(bytes.get(..len).unwrap_or(&bytes)) {
        Ok(format) => format,
        Err(refusal) if query && refusal.query == MMSYSERR_NOERROR => return MMSYSERR_NOERROR,
        Err(_) if converting => return fail(WAVERR_BADFORMAT),
        Err(refusal) if query || (mapper && refusal.query != MMSYSERR_NOERROR) => return fail(refusal.query),
        Err(refusal) => return fail(refusal.open),
    };
    if query {
        return MMSYSERR_NOERROR;
    }
    match open(id, format, Notify { kind, target: callback, instance }) {
        Ok(device) => {
            // The program hears of the opening before it has the handle.
            device.tell(WOM_OPEN, 0);
            // SAFETY: the caller's pointer, not null.
            unsafe { out.write_unaligned(device.handle) };
            MMSYSERR_NOERROR
        }
        Err(error) => fail(error),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn waveOutClose(handle: usize) -> u32 {
    let (device, thread) = {
        let mut devices = DEVICES.lock();
        let Some(i) = devices.iter().position(|d| d.handle == handle) else {
            return MMSYSERR_INVALHANDLE;
        };
        let thread = {
            let mut state = devices[i].state.lock();
            if !state.queue.is_empty() || !state.finished.is_empty() {
                return WAVERR_STILLPLAYING;
            }
            state.closed = true;
            state.output.event.set();
            state.thread
        };
        (devices.remove(i), thread)
    };
    // SAFETY: the worker's handle, closed here only. It ends as soon as it
    // sees `closed`; in a callback of its own there is nothing to wait for.
    unsafe {
        if !device.on_worker() {
            sys::WaitForSingleObject(thread, sys::INFINITE);
        }
        sys::CloseHandle(thread);
    }
    device.tell(WOM_CLOSE, 0);
    MMSYSERR_NOERROR
}

// ----------------------------------------------------------- headers ----

/// A header's flags, if its size and flags are good.
unsafe fn header_flags(header: *const WaveHdr, size: u32) -> Result<u32, u32> {
    if header.is_null() || size < HEADER_BYTES {
        return Err(MMSYSERR_INVALPARAM);
    }
    // SAFETY: the caller's header.
    match unsafe { (*header).flags } {
        flags if flags & !WHDR_VALID != 0 => Err(MMSYSERR_INVALPARAM),
        flags => Ok(flags),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn waveOutPrepareHeader(handle: usize, header: *mut WaveHdr, size: u32) -> u32 {
    // SAFETY: the caller's header.
    let flags = match unsafe { header_flags(header, size) } {
        Ok(flags) => flags,
        Err(error) => return error,
    };
    if flags & WHDR_PREPARED != 0 {
        return MMSYSERR_NOERROR; // whoever's it is
    }
    if device(handle).is_none() {
        return MMSYSERR_INVALHANDLE;
    }
    // SAFETY: as above.
    unsafe { (*header).flags = flags & !(WHDR_DONE | WHDR_INQUEUE) | WHDR_PREPARED };
    MMSYSERR_NOERROR
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn waveOutUnprepareHeader(handle: usize, header: *mut WaveHdr, size: u32) -> u32 {
    // SAFETY: the caller's header.
    let flags = match unsafe { header_flags(header, size) } {
        Ok(flags) => flags,
        Err(error) => return error,
    };
    if flags & WHDR_INQUEUE != 0 {
        return WAVERR_STILLPLAYING;
    }
    if flags & WHDR_PREPARED == 0 {
        return MMSYSERR_NOERROR;
    }
    if device(handle).is_none() {
        return MMSYSERR_INVALHANDLE;
    }
    // SAFETY: as above.
    unsafe { (*header).flags = flags & !WHDR_PREPARED };
    MMSYSERR_NOERROR
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn waveOutWrite(handle: usize, header: *mut WaveHdr, size: u32) -> u32 {
    // SAFETY: the caller's header.
    let flags = match unsafe { header_flags(header, size) } {
        Ok(flags) => flags,
        Err(error) => return error,
    };
    if flags & WHDR_PREPARED == 0 {
        return WAVERR_UNPREPARED;
    }
    if flags & WHDR_INQUEUE != 0 {
        return WAVERR_STILLPLAYING;
    }
    let Some(device) = device(handle) else {
        return MMSYSERR_INVALHANDLE;
    };
    // SAFETY: as above.
    let WaveHdr { data, bytes, loops, .. } = unsafe { header.read_unaligned() };
    if data.is_null() && bytes != 0 {
        return MMSYSERR_INVALPARAM;
    }
    let mut state = device.state.lock();
    if state.closed {
        return MMSYSERR_INVALHANDLE;
    }
    // SAFETY: as above; before the worker can see the header.
    unsafe { (*header).flags = flags & !WHDR_DONE | WHDR_INQUEUE };
    let frames = (bytes as usize / state.output.frame) as u64; // a cut frame is not played
    state.queue.push_back(Queued { header: header as usize, data: data as usize, frames, flags, loops, end: 0, last: false });
    state.output.event.set();
    MMSYSERR_NOERROR
}

// ----------------------------------------------------------- playing ----

/// Runs `f` on an open device's state; the error for any other handle.
fn with(handle: usize, f: impl FnOnce(&mut State)) -> u32 {
    let Some(device) = device(handle) else {
        return MMSYSERR_INVALHANDLE;
    };
    f(&mut device.state.lock());
    MMSYSERR_NOERROR
}

#[unsafe(no_mangle)]
pub extern "system" fn waveOutPause(handle: usize) -> u32 {
    with(handle, |state| {
        state.paused = true;
        state.output.stop();
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn waveOutRestart(handle: usize) -> u32 {
    with(handle, |state| {
        state.paused = false;
        state.output.event.set();
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn waveOutBreakLoop(handle: usize) -> u32 {
    with(handle, |state| {
        state.break_loop();
        state.output.event.set();
    })
}

/// Returns once the program has every header back.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn waveOutReset(handle: usize) -> u32 {
    let Some(device) = device(handle) else {
        return MMSYSERR_INVALHANDLE;
    };
    {
        let mut state = device.state.lock();
        if state.closed {
            return MMSYSERR_INVALHANDLE;
        }
        state.reset();
        state.waiting = true;
        device.drained.clear();
    }
    if device.on_worker() {
        device.deliver();
    } else {
        device.wake();
        device.drained.wait(sys::INFINITE);
    }
    MMSYSERR_NOERROR
}

/// waveOutGetPosition(handle, in and out MMTIME, size). Windows takes any
/// size, and answers in bytes what is not asked in samples.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn waveOutGetPosition(handle: usize, time: *mut MmTime, _size: u32) -> u32 {
    if time.is_null() {
        return MMSYSERR_INVALPARAM;
    }
    let Some(device) = device(handle) else {
        return MMSYSERR_INVALHANDLE;
    };
    let (frames, frame) = {
        let mut state = device.state.lock();
        (state.position(), state.output.frame as u64)
    };
    // SAFETY: the caller's MMTIME. (Positions wrap at 32 bits.)
    unsafe {
        if (*time).kind == TIME_SAMPLES {
            (*time).value = frames as u32;
        } else {
            (*time).kind = TIME_BYTES;
            (*time).value = (frames * frame) as u32;
        }
    }
    MMSYSERR_NOERROR
}

// ------------------------------------------- pitch, rate and volume ----

#[unsafe(no_mangle)]
pub unsafe extern "system" fn waveOutGetPitch(handle: usize, pitch: *mut u32) -> u32 {
    if pitch.is_null() {
        return MMSYSERR_INVALPARAM;
    }
    waveOutSetPitch(handle, 0)
}

#[unsafe(no_mangle)]
pub extern "system" fn waveOutSetPitch(handle: usize, _pitch: u32) -> u32 {
    if device(handle).is_some() { MMSYSERR_NOTSUPPORTED } else { MMSYSERR_INVALHANDLE }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn waveOutGetPlaybackRate(handle: usize, rate: *mut u32) -> u32 {
    if rate.is_null() {
        return MMSYSERR_INVALPARAM;
    }
    // SAFETY: the caller's pointer.
    with(handle, |state| unsafe { rate.write_unaligned(state.rate()) })
}

/// Faster or slower, and higher or lower with it.
#[unsafe(no_mangle)]
pub extern "system" fn waveOutSetPlaybackRate(handle: usize, rate: u32) -> u32 {
    with(handle, |state| state.set_rate(rate.clamp(SLOWEST, FASTEST)))
}

/// Whether a handle argument is the id of the device or of the mapper.
fn is_id(handle: usize) -> bool {
    handle == 0 || is_mapper(handle)
}

/// (HWAVEOUT)WAVE_MAPPER, with its sign extended or not.
fn is_mapper(handle: usize) -> bool {
    handle == usize::MAX || handle == WAVE_MAPPER as usize
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn waveOutGetVolume(handle: usize, volume: *mut u32) -> u32 {
    if volume.is_null() {
        return MMSYSERR_INVALPARAM;
    }
    let value = if is_id(handle) {
        VOLUME.load(Ordering::Relaxed)
    } else if let Some(device) = device(handle) {
        device.state.lock().volume
    } else {
        return MMSYSERR_BADDEVICEID;
    };
    // SAFETY: the caller's pointer.
    unsafe { volume.write_unaligned(value) };
    MMSYSERR_NOERROR
}

/// The volume of an open device or, by its id, of all this program's open
/// ones and those it opens later. Other programs keep theirs.
#[unsafe(no_mangle)]
pub extern "system" fn waveOutSetVolume(handle: usize, volume: u32) -> u32 {
    if is_id(handle) {
        let devices = DEVICES.lock();
        VOLUME.store(volume, Ordering::Relaxed);
        for device in devices.iter() {
            device.state.lock().set_volume(volume);
        }
    } else if let Some(device) = device(handle) {
        device.state.lock().set_volume(volume);
    } else {
        return MMSYSERR_BADDEVICEID;
    }
    MMSYSERR_NOERROR
}

// ----------------------------------------------- what there is to know ----

#[unsafe(no_mangle)]
pub unsafe extern "system" fn waveOutGetID(handle: usize, id: *mut u32) -> u32 {
    if id.is_null() {
        return MMSYSERR_INVALPARAM;
    }
    let Some(device) = device(handle) else {
        return MMSYSERR_INVALHANDLE;
    };
    // SAFETY: the caller's pointer.
    unsafe { id.write_unaligned(device.id) };
    MMSYSERR_NOERROR
}

/// WAVEOUTCAPS up to its name, and after it.
fn caps(mapper: bool) -> ([u8; 8], &'static str, [u8; 12]) {
    const FORMATS: u32 = 0xF_FFFF; // every WAVE_FORMAT_* there is
    const SUPPORT: u32 = 0x2E; // playback rate, volume, left and right, exact positions
    let (product, version, name): (u16, u32, _) = if mapper { (2, 0x500, "OpOS Sound Mapper") } else { (0xFFFF, 0, "OpOS Audio") };
    let (mut head, mut tail) = ([0; 8], [0; 12]);
    head[..2].copy_from_slice(&1u16.to_le_bytes()); // MM_MICROSOFT
    head[2..4].copy_from_slice(&product.to_le_bytes());
    head[4..].copy_from_slice(&version.to_le_bytes());
    tail[..4].copy_from_slice(&FORMATS.to_le_bytes());
    tail[4..6].copy_from_slice(&2u16.to_le_bytes()); // channels
    tail[8..].copy_from_slice(&SUPPORT.to_le_bytes());
    (head, name, tail)
}

/// Whether waveOutGetDevCaps's `id` (an id, or an open device) is the
/// mapper; `None`: there is no such device.
fn caps_device(id: usize) -> Option<bool> {
    if is_id(id) { Some(is_mapper(id)) } else { device(id).map(|d| d.id == WAVE_MAPPER) }
}

const CAPS_A_BYTES: usize = 52;
const CAPS_W_BYTES: usize = 84;
/// WAVEOUTCAPS2: three GUIDs more, which are zeros here.
const CAPS2_W_BYTES: usize = CAPS_W_BYTES + 48;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn waveOutGetDevCapsA(id: usize, out: *mut u8, size: u32) -> u32 {
    if size == 0 {
        return MMSYSERR_NOERROR;
    }
    if out.is_null() {
        return MMSYSERR_INVALPARAM;
    }
    let Some(mapper) = caps_device(id) else {
        return MMSYSERR_BADDEVICEID;
    };
    let (head, name, tail) = caps(mapper);
    let mut bytes = [0u8; CAPS_A_BYTES];
    bytes[..8].copy_from_slice(&head);
    for (to, from) in bytes[8..39].iter_mut().zip(name.bytes()) {
        *to = from;
    }
    bytes[40..].copy_from_slice(&tail);
    // SAFETY: `size` bytes of the caller's, of which no more are written.
    unsafe { core::ptr::copy_nonoverlapping(bytes.as_ptr(), out, bytes.len().min(size as usize)) };
    MMSYSERR_NOERROR
}

/// (Unlike the A form, it wants room for the whole structure.)
#[unsafe(no_mangle)]
pub unsafe extern "system" fn waveOutGetDevCapsW(id: usize, out: *mut u8, size: u32) -> u32 {
    if size == 0 {
        return MMSYSERR_NOERROR;
    }
    if out.is_null() {
        return MMSYSERR_INVALPARAM;
    }
    let Some(mapper) = caps_device(id) else {
        return MMSYSERR_BADDEVICEID;
    };
    if (size as usize) < CAPS_W_BYTES {
        return MMSYSERR_INVALPARAM;
    }
    let (head, name, tail) = caps(mapper);
    let mut bytes = [0u8; CAPS2_W_BYTES];
    bytes[..8].copy_from_slice(&head);
    for (to, from) in bytes[8..70].chunks_exact_mut(2).zip(name.encode_utf16()) {
        to.copy_from_slice(&from.to_le_bytes());
    }
    bytes[72..CAPS_W_BYTES].copy_from_slice(&tail);
    // SAFETY: `size` bytes of the caller's, of which no more are written.
    unsafe { core::ptr::copy_nonoverlapping(bytes.as_ptr(), out, bytes.len().min(size as usize)) };
    MMSYSERR_NOERROR
}

/// waveOutMessage(handle or id, message, two parameters): what programs ask
/// a driver directly. Only the questions that have an answer without one.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn waveOutMessage(handle: usize, message: u32, one: usize, two: usize) -> u32 {
    const DRV_QUERYMAPPABLE: u32 = 0x805;
    const DRVM_MAPPER_PREFERRED_GET: u32 = 0x2015;
    if !is_id(handle) {
        return if device(handle).is_some() { MMSYSERR_NOTSUPPORTED } else { MMSYSERR_BADDEVICEID };
    }
    match message {
        DRV_QUERYMAPPABLE => MMSYSERR_NOERROR,
        DRVM_MAPPER_PREFERRED_GET => {
            let (id, flags) = (one as *mut u32, two as *mut u32);
            if !is_mapper(handle) || id.is_null() || flags.is_null() {
                return MMSYSERR_INVALPARAM;
            }
            // SAFETY: the caller's two DWORDs.
            unsafe {
                id.write_unaligned(0);
                flags.write_unaligned(0);
            }
            MMSYSERR_NOERROR
        }
        _ => MMSYSERR_NOTSUPPORTED,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn waveOutGetErrorTextA(code: u32, out: *mut u8, size: u32) -> u32 {
    // SAFETY: the caller's buffer.
    unsafe { errors::give_a(Kind::Wave, code, out, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn waveOutGetErrorTextW(code: u32, out: *mut u16, size: u32) -> u32 {
    // SAFETY: the caller's buffer.
    unsafe { errors::give_w(Kind::Wave, code, out, size) }
}
