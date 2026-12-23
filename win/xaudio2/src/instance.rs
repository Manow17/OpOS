//! The engine object (IXAudio2 of 2.9 and of 2.7) and the thread that mixes.
//!
//! Two locks. `pass` is held for a whole mixing pass, program callbacks
//! included; what must not happen during one (DestroyVoice, StopEngine, new
//! sends or effects) takes it, and so waits for the pass, as measured on
//! Windows. `lock` guards the engine and the voices' own fields; the mixing
//! thread gives it up around every callback of the program and around its
//! effects' Process and SetParameters, so that one that waits holds up none of
//! the other calls, and a program's own lock taken on both sides cannot
//! deadlock. The engine is reached through `engine`, null while its holder
//! works on it: a call from a SetParameters that comes at once, inside
//! SetEffectParameters, finds it null and is refused. Other threads may have
//! to wait for such a one, as on Windows.

use crate::abi::{E_INVALID_CALL, EngineCallbackTable, Performance, VoiceCallbackTable, table};
use crate::sys::{self, Event, Lock, Thread};
use crate::voice::{Kind, Sent, Voice};
use alloc::boxed::Box;
use alloc::vec;
use alloc::vec::Vec;
use core::cell::UnsafeCell;
use core::ffi::c_void;
use core::ptr::null_mut;
use core::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, Ordering};
use opos_audioclient::Stream;
use opos_com::{Face, Guid, Head};
use opos_winabi::audio::{SAMPLE_F32, StreamFormat};
use opos_xaudio::{Engine, Event as Mixed};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Version {
    /// `xaudio2_7.dll`: checks almost no argument.
    V7,
    /// `xaudio2_9.dll`, and `xaudio2_8.dll`, which forwards to it.
    V9,
}

/// IUnknown of the engine: without a place for the answer it gives
/// XAudio2's own code.
pub const UNKNOWN: opos_com::Unknown = opos_com::Unknown { query, ..opos_com::UNKNOWN };

unsafe extern "system" fn query(this: *mut c_void, iid: *const Guid, out: *mut *mut c_void) -> i32 {
    if out.is_null() {
        return E_INVALID_CALL;
    }
    // SAFETY: as this function's caller promises.
    unsafe { opos_com::query(this, iid, out) }
}

/// XAUDIO2_1024_QUANTUM.
pub const QUANTUM_1024: u32 = 0x8000;

/// Work on the engine that waits for the end of a pass.
pub type Later = Box<dyn FnOnce(&mut Engine, &Voices)>;

/// Milliseconds the mixing thread waits at most before it looks again.
const PATIENCE: u32 = 10;
/// Passes kept ahead of what the mixer has read.
const AHEAD: u32 = 2;

#[repr(C)]
pub struct Instance {
    pub head: Head,
    /// IUnknown is another pointer than IXAudio2 (measured).
    pub identity: Face<opos_com::Unknown>,
    pub main: Face<()>,
    pub extension: Face<()>,
    pub version: Version,
    pub flags: u32,
    pub processor: u32,
    pass: Lock,
    lock: Lock,
    engine: AtomicPtr<Engine>,
    voices: UnsafeCell<Voices>,
    /// The program's engine callbacks, under a lock of their own.
    list: Lock,
    callbacks: UnsafeCell<Vec<*mut c_void>>,
    /// Where the mix goes, under `pass`.
    output: UnsafeCell<Option<Output>>,
    /// What 2.7's programs ask from inside a pass that must wait for its
    /// end, under `lock`.
    later: UnsafeCell<Vec<Later>>,
    wake: Event,
    running: AtomicBool,
    /// Whether there ever was a pass.
    passed: AtomicBool,
    quit: AtomicBool,
    thread: UnsafeCell<Option<Thread>>,
    pub figures: Figures,
}

/// What GetPerformanceData gives, counted by the mixing thread.
#[derive(Default)]
pub struct Figures {
    pub mixing: core::sync::atomic::AtomicU64,
    pub since: core::sync::atomic::AtomicU64,
    pub shortest: AtomicU32,
    pub longest: AtomicU32,
    pub glitches: AtomicU32,
    pub memory: AtomicU32,
    pub latency: AtomicU32,
}

#[derive(Default)]
pub struct Voices {
    /// By id, which only grows.
    all: Vec<*mut Voice>,
    pub master: *mut Voice,
}

/// The mastering voice's way out: a stream, or without one the clock.
struct Output {
    stream: Option<Stream>,
    /// The mixer reads the stream: from when it is full for the first time.
    started: bool,
    samples: Vec<f32>,
    frames: u32,
    rate: u32,
    /// Without a stream: when the next pass is due.
    next: u64,
}

impl Voices {
    pub fn add(&mut self, voice: *mut Voice) {
        self.all.push(voice);
    }
    pub fn remove(&mut self, voice: *mut Voice) {
        self.all.retain(|v| *v != voice);
        if self.master == voice {
            // The one before it, of which only 2.7 has any.
            let earlier = self.iter().filter(|v| matches!(v.kind, Kind::Master | Kind::LaterMaster)).last();
            self.master = earlier.map_or(null_mut(), |v| (&raw const *v).cast_mut());
        }
    }
    pub fn iter(&self) -> impl Iterator<Item = &Voice> {
        // SAFETY: the list holds living voices only.
        self.all.iter().map(|v| unsafe { &**v })
    }
    fn find(&self, id: opos_xaudio::Voice) -> Option<&Voice> {
        // SAFETY: as in `iter`.
        let at = self.all.binary_search_by_key(&id.0, |v| unsafe { (**v).id.0 }).ok()?;
        // SAFETY: as in `iter`.
        Some(unsafe { &*self.all[at] })
    }
    /// The voice whose sound goes to the device, or null.
    pub fn first_master(&self) -> *mut Voice {
        self.iter().find(|v| v.kind == Kind::Master).map_or(null_mut(), |v| (&raw const *v).cast_mut())
    }
    /// Whether a voice sends to `voice`.
    pub fn sent_to(&self, voice: *mut Voice) -> bool {
        self.iter().any(|v| v.sends().iter().any(|s| s.to == voice))
    }
    /// The newest voice nobody sends to.
    fn free(&self) -> Option<*mut Voice> {
        self.all.iter().rev().copied().find(|v| !self.sent_to(*v))
    }
    /// Whether all that `sends` lead to are still there.
    pub fn hold(&self, sends: &[Sent]) -> bool {
        sends.iter().all(|s| self.all.contains(&s.to))
    }
    /// Whether `voice` (a program's pointer) is one of this engine's.
    pub fn has(&self, voice: *const c_void) -> bool {
        self.all.iter().any(|v| v.cast_const().cast() == voice)
    }
}

impl Instance {
    /// A new engine with one reference; None without memory or handles.
    pub fn new(version: Version, kind: &'static opos_com::Kind, main: &'static (), extension: &'static (), flags: u32, processor: u32) -> Option<*mut Instance> {
        let wake = Event::new()?;
        let (numerator, denominator) = quantum(flags);
        let object = Box::into_raw(Box::new(Instance {
            head: Head { refs: AtomicU32::new(1), kind },
            identity: Face { table: &UNKNOWN, object: null_mut() },
            main: Face { table: main, object: null_mut() },
            extension: Face { table: extension, object: null_mut() },
            version,
            flags,
            processor,
            pass: Lock::new(),
            lock: Lock::new(),
            engine: AtomicPtr::new(Box::into_raw(Box::new(started(Engine::with_quantum(numerator, denominator))))),
            voices: UnsafeCell::default(),
            list: Lock::new(),
            callbacks: UnsafeCell::default(),
            output: UnsafeCell::new(None),
            later: UnsafeCell::default(),
            wake,
            running: AtomicBool::new(true),
            passed: AtomicBool::new(false),
            quit: AtomicBool::new(false),
            thread: UnsafeCell::new(None),
            figures: Figures { shortest: AtomicU32::new(u32::MAX), since: cycles().into(), ..Figures::default() },
        }));
        // SAFETY: made above and not yet given to anyone.
        unsafe {
            (*object).identity.object = object.cast();
            (*object).main.object = object.cast();
            (*object).extension.object = object.cast();
            for lock in [&(*object).pass, &(*object).lock, &(*object).list] {
                lock.init();
            }
        }
        Some(object)
    }

    /// The object behind one of its interface pointers.
    ///
    /// # Safety
    /// `this` is a face of a living Instance.
    pub unsafe fn of<'a>(this: *mut c_void) -> &'a Instance {
        // SAFETY: the caller's contract; the head is the object's first field.
        unsafe { &*(*this.cast::<Face<()>>()).object.cast() }
    }

    /// The last reference is gone: the thread, the voices, the engine.
    ///
    /// # Safety
    /// `head` is an Instance nobody else has.
    pub unsafe fn destroy(head: *mut Head) {
        // SAFETY: the caller's contract. The thread ends before anything it
        // uses does.
        unsafe {
            let object = head.cast::<Instance>();
            (*object).quit.store(true, Ordering::Release);
            (*object).wake.set();
            drop((*(*object).thread.get()).take());
            // The order in which voices may go: who sends before who is sent to.
            while let Some(next) = (*(*object).voices.get()).free() {
                if (*object).passed.load(Ordering::Relaxed) {
                    (*next).reset_effects();
                }
                drop(Voice::end(&*object, next));
                // The process ends, and took the thread out of the middle of
                // a pass: the engine lets no voice go then. All of it stays.
                if (*(*object).voices.get()).has(next.cast_const().cast()) {
                    return;
                }
            }
            drop(Box::from_raw((*object).engine.load(Ordering::Acquire)));
            drop(Box::from_raw(object));
        }
    }

    /// The seconds of a pass, as a fraction.
    pub fn quantum(&self) -> (u32, u32) {
        quantum(self.flags)
    }

    /// Frames of a pass at `rate`, at most.
    pub fn frames(&self, rate: u32) -> u32 {
        let (numerator, denominator) = self.quantum();
        (rate * numerator).div_ceil(denominator)
    }

    /// Whether the caller is the mixing thread, inside a callback or effect.
    pub fn inside(&self) -> bool {
        self.pass.mine()
    }

    /// Works on the engine and the voices. None when the call comes from
    /// within the engine's own work (an effect's SetParameters, see above).
    pub fn with<R>(&self, work: impl FnOnce(&mut Engine, &mut Voices) -> R) -> Option<R> {
        self.lock.enter();
        let engine = self.engine.swap(null_mut(), Ordering::Relaxed);
        let result = if engine.is_null() {
            None
        } else {
            // SAFETY: under the lock, and nobody else has the pointer: it was
            // taken out of `engine` for the time of `work`.
            let r = unsafe { work(&mut *engine, &mut *self.voices.get()) };
            self.engine.store(engine, Ordering::Relaxed);
            Some(r)
        };
        self.lock.leave();
        result
    }

    /// Reads or writes what the voices keep themselves, which needs no
    /// engine: it works from within its work as well.
    pub fn locked<R>(&self, work: impl FnOnce() -> R) -> R {
        self.lock.enter();
        let result = work();
        self.lock.leave();
        result
    }

    /// Keeps `work` for the end of the pass this is called in.
    pub fn after_pass(&self, work: Later) {
        // SAFETY: under the lock.
        self.locked(|| unsafe { (*self.later.get()).push(work) });
    }

    /// Does what waited for the end of the pass (under both locks).
    fn catch_up(&self, engine: &mut Engine) {
        // SAFETY: under the lock.
        let (later, voices) = unsafe { (&mut *self.later.get(), &*self.voices.get()) };
        for work in core::mem::take(later) {
            work(engine, voices);
        }
    }

    /// Whether the engine is started.
    pub fn runs(&self) -> bool {
        self.running.load(Ordering::Relaxed)
    }

    /// Works on the engine as `with` does, but between two passes.
    pub fn between_passes<R>(&self, work: impl FnOnce(&mut Engine, &mut Voices) -> R) -> Option<R> {
        self.pass.enter();
        let result = self.with(work);
        self.pass.leave();
        result
    }

    /// FlushSourceBuffers. The next pass tells the ends of the buffers that
    /// go; when there will be none, this call does.
    pub fn flush(&self, voice: opos_xaudio::Voice) {
        self.lend(|engine, event| {
            let _ = engine.flush(voice, event);
        });
    }

    /// Lets the engine work and tell the program of it meanwhile.
    fn lend(&self, work: impl FnOnce(&mut Engine, &mut dyn FnMut(&mut Engine, Mixed))) {
        self.lock.enter();
        let engine = self.engine.swap(null_mut(), Ordering::Relaxed);
        if !engine.is_null() {
            // SAFETY: as in `with`; `event` lends the engine out while the
            // program is called.
            unsafe { work(&mut *engine, &mut |engine, event| self.event(engine, event)) };
            self.engine.store(engine, Ordering::Relaxed);
        }
        self.lock.leave();
    }

    /// Ends `voice` once the pass is over, unless another sends to it.
    pub fn destroy_voice(&self, voice: *mut Voice) {
        self.pass.enter();
        // SAFETY: a voice of this engine, and `pass` is held.
        let effects = unsafe { Voice::end(self, voice) };
        self.pass.leave();
        // A program's effect may do anything as it ends.
        drop(effects);
    }

    // ------------------------------------------------------ callbacks ----

    pub fn register(&self, callback: *mut c_void) {
        self.list.enter();
        // SAFETY: under `list`.
        unsafe { (*self.callbacks.get()).push(callback) };
        self.list.leave();
    }

    pub fn unregister(&self, callback: *mut c_void) {
        self.list.enter();
        // SAFETY: under `list`.
        let list = unsafe { &mut *self.callbacks.get() };
        if let Some(at) = list.iter().position(|c| *c == callback) {
            list.remove(at);
        }
        self.list.leave();
    }

    fn tell_all(&self, call: impl Fn(&EngineCallbackTable, *mut c_void)) {
        self.list.enter();
        // SAFETY: under `list`; the program keeps what it registered alive.
        unsafe {
            // A callback of 2.7 may register another one meanwhile.
            let mut i = 0;
            while let list = &*self.callbacks.get()
                && let Some(&c) = list.get(i)
            {
                call(table(c), c);
                i += 1;
            }
        }
        self.list.leave();
    }

    /// One event of a pass, on the mixing thread, which holds both locks:
    /// `lock` is given up while the program's callback or effect runs.
    fn event(&self, engine: &mut Engine, event: Mixed) {
        let open = |engine: &mut Engine, call: &mut dyn FnMut()| {
            self.engine.store(engine, Ordering::Relaxed);
            self.lock.leave();
            call();
            self.lock.enter();
            self.engine.store(null_mut(), Ordering::Relaxed);
        };
        let callback = |voice| {
            // SAFETY: under the lock; a voice lives at least until the pass ends.
            unsafe { (*self.voices.get()).find(voice) }.map_or(null_mut(), |v| v.callback)
        };
        // SAFETY (all of the calls below): the program's callback object, as
        // it gave it, alive as long as the voice.
        let tell = |engine: &mut Engine, voice, call: &dyn Fn(&VoiceCallbackTable, *mut c_void)| {
            let c = callback(voice);
            if !c.is_null() {
                open(engine, &mut || call(unsafe { table(c) }, c));
            }
        };
        match event {
            Mixed::PassStart => open(engine, &mut || self.tell_all(|t, c| unsafe { (t.pass_start)(c) })),
            Mixed::PassEnd => open(engine, &mut || self.tell_all(|t, c| unsafe { (t.pass_end)(c) })),
            Mixed::VoicePassStart(v, bytes) => {
                // SAFETY: under the lock, as in `callback`.
                let bytes = unsafe { (*self.voices.get()).find(v) }.map_or(bytes, |voice| voice.wanted(engine, bytes));
                tell(engine, v, &|t, c| unsafe { (t.pass_start)(c, bytes) });
            }
            Mixed::VoicePassEnd(v) => tell(engine, v, &|t, c| unsafe { (t.pass_end)(c) }),
            Mixed::StreamEnd(v) => tell(engine, v, &|t, c| unsafe { (t.stream_end)(c) }),
            Mixed::Effects(aside) => open(engine, &mut || aside.run()),
            Mixed::Parameters(told) => open(engine, &mut || told.run()),
            Mixed::BufferStart(v, token) => {
                let context = Voice::context(token);
                tell(engine, v, &|t, c| unsafe { (t.buffer_start)(c, context) });
            }
            Mixed::LoopEnd(v, token) => {
                let context = Voice::context(token);
                tell(engine, v, &|t, c| unsafe { (t.loop_end)(c, context) });
            }
            Mixed::BufferEnd(v, token) => {
                let context = Voice::context(token);
                // The engine reads its samples no more.
                // SAFETY: under the lock, as in `callback`.
                if let Some(voice) = unsafe { (*self.voices.get()).find(v) } {
                    voice.ended(token);
                }
                tell(engine, v, &|t, c| unsafe { (t.buffer_end)(c, context) });
            }
        }
    }

    // --------------------------------------------------------- mixing ----

    pub fn run(&self, on: bool) {
        // Taking `pass` waits for one that runs.
        self.pass.enter();
        self.running.store(on, Ordering::Relaxed);
        // What waited for a pass that will not come acts here.
        self.lend(|engine, event| {
            if on {
                engine.start();
            } else {
                engine.stop(event);
                self.catch_up(engine);
            }
        });
        // SAFETY: under `pass`.
        if let Some(output) = unsafe { &mut *self.output.get() } {
            output.next = sys::now();
            if let Some(stream) = output.stream.as_ref().filter(|_| !on) {
                let _ = stream.stop();
                output.started = false;
            }
        }
        self.pass.leave();
        self.wake.set();
    }

    pub fn performance(&self) -> Performance {
        let mut figures = self.figures.read();
        self.with(|engine, voices| voices.iter().for_each(|v| v.count(engine, &mut figures)));
        figures
    }

    /// The mastering voice is there: opens its way out and starts the thread.
    pub fn open_output(&self, channels: u32, rate: u32) {
        let frames = self.frames(rate);
        let format = StreamFormat { rate, channels: channels.min(8), mask: 0, sample: SAMPLE_F32, ring: frames * (AHEAD + 2), flags: 0, session: [0; 16] };
        // Without a device the graph runs on by the clock, as Windows's
        // "virtual audio client" does.
        let stream = (channels <= 8).then(|| Stream::open(&format).ok()).flatten();
        self.pass.enter();
        if let Some(stream) = &stream {
            let _ = stream.set_event(self.wake.0);
        }
        // SAFETY: under `pass`; the thread's slot is touched only here and at the end.
        unsafe {
            *self.output.get() = Some(Output { stream, started: false, samples: vec![0.0; (frames * channels) as usize], frames, rate, next: sys::now() });
            let thread = &mut *self.thread.get();
            if thread.is_none() {
                *thread = Thread::start(mixing, self as *const Instance as usize);
            }
        }
        self.pass.leave();
        self.wake.set();
    }

    /// The mastering voice is gone (under `pass`, or without the thread).
    pub fn close_output(&self) {
        // SAFETY: under `pass`.
        drop(unsafe { (*self.output.get()).take() });
    }

    /// One pass if one is due.
    fn turn(&self) -> bool {
        self.pass.enter();
        // SAFETY: under `pass`.
        let output = unsafe { &mut *self.output.get() };
        let due = self.running.load(Ordering::Relaxed)
            && !self.quit.load(Ordering::Relaxed)
            && output.as_ref().is_some_and(|o| match &o.stream {
                Some(s) => s.padding() < o.frames * AHEAD,
                None => sys::now() >= o.next,
            });
        if let Some(output) = output.as_mut().filter(|_| due) {
            self.passed.store(true, Ordering::Relaxed);
            let from = cycles();
            self.lend(|engine, event| {
                engine.run(&mut output.samples, event);
                self.catch_up(engine);
            });
            self.figures.pass(cycles() - from);
            self.figures.latency.store(output.frames * AHEAD, Ordering::Relaxed);
            self.figures.memory.store((output.samples.len() * 4) as u32, Ordering::Relaxed);
            output.write();
            self.figures.glitches.store(output.glitches(), Ordering::Relaxed);
        } else if let Some(output) = output.as_mut().filter(|_| self.running.load(Ordering::Relaxed)) {
            output.start();
        }
        self.pass.leave();
        due
    }
}

impl Output {
    /// Lets the mixer begin, now that there is something ahead of it.
    fn start(&mut self) {
        if let Some(stream) = self.stream.as_ref().filter(|_| !self.started) {
            self.started = stream.start().is_ok();
        }
    }

    /// Passes the mixer had to do without.
    fn glitches(&self) -> u32 {
        let starved = self.stream.as_ref().and_then(|s| s.info().ok()).map_or(0, |i| i.starved);
        starved.div_ceil(self.frames.into()) as u32
    }

    /// Hands the pass's samples on.
    fn write(&mut self) {
        let Some(stream) = &mut self.stream else {
            // Behind by more than a tenth of a second: start afresh.
            let (period, now) = (sys::frequency() * u64::from(self.frames) / u64::from(self.rate), sys::now());
            self.next = if now > self.next + 10 * period { now } else { self.next } + period;
            return;
        };
        let samples = self.samples.as_ptr().cast::<u8>();
        let (first, second) = stream.space(self.frames);
        let (first, second): (*mut [u8], *mut [u8]) = (first, second);
        let cut = first.len().min(self.samples.len() * 4);
        let rest = second.len().min(self.samples.len() * 4 - cut);
        // SAFETY: the ring's two parts, which are ours until `commit`, and
        // the floats seen as their bytes.
        unsafe {
            first.cast::<u8>().copy_from_nonoverlapping(samples, cut);
            second.cast::<u8>().copy_from_nonoverlapping(samples.add(cut), rest);
        }
        stream.commit(self.frames);
    }
}

impl Figures {
    fn pass(&self, cycles: u64) {
        let short = cycles.min(u32::MAX as u64) as u32;
        self.mixing.fetch_add(cycles, Ordering::Relaxed);
        self.shortest.fetch_min(short, Ordering::Relaxed);
        self.longest.fetch_max(short, Ordering::Relaxed);
    }
}

impl Figures {
    /// What there is to tell since it was last asked.
    fn read(&self) -> Performance {
        let now = cycles();
        let shortest = self.shortest.swap(u32::MAX, Ordering::Relaxed);
        Performance {
            audio_cycles: self.mixing.swap(0, Ordering::Relaxed),
            total_cycles: now - self.since.swap(now, Ordering::Relaxed),
            min_cycles: if shortest == u32::MAX { 0 } else { shortest },
            max_cycles: self.longest.swap(0, Ordering::Relaxed),
            glitches: self.glitches.load(Ordering::Relaxed),
            memory: self.memory.load(Ordering::Relaxed),
            latency: self.latency.load(Ordering::Relaxed),
            ..Performance::default()
        }
    }
}

fn quantum(flags: u32) -> (u32, u32) {
    if flags & QUANTUM_1024 != 0 { (8, 375) } else { (1, opos_xaudio::QUANTUM as u32) }
}

/// An engine runs from its beginning.
fn started(mut engine: Engine) -> Engine {
    engine.start();
    engine
}

/// The processor's time stamp counter, in which Windows counts too.
pub fn cycles() -> u64 {
    // SAFETY: every x86-64 processor has it.
    unsafe { core::arch::x86_64::_rdtsc() }
}

unsafe extern "system" fn mixing(instance: usize) -> u32 {
    // SAFETY: the Instance waits for this thread before it goes.
    let instance = unsafe { &*(instance as *const Instance) };
    sys::raise_priority();
    while !instance.quit.load(Ordering::Acquire) {
        if !instance.turn() {
            instance.wake.wait(PATIENCE);
        }
    }
    0
}
