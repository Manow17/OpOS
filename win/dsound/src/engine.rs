//! The one stream of the process that every DirectSound buffer is mixed
//! into, and the thread that keeps it filled.
//!
//! Everything DirectSound knows lies in [`STATE`] behind one lock: the
//! programs' calls hold it for a few instructions, the thread for the
//! mixing of a period. The COM objects hold keys into it and nothing else,
//! so a buffer released in the middle of a pass is simply gone from the
//! next one.
//!
//! Time passes as it does in Windows's DirectSound (measured,
//! `win/tests/c/dsplay.c`): in passes of 10 ms, each of which takes the
//! next 10 ms from every buffer that plays. A buffer's write cursor is what
//! has been mixed, its play cursor stays [`BEHIND`] it, a sound has ended
//! once it is mixed, and events are set in the pass that moves the cursor
//! over their offset.

use crate::memory::Block;
use crate::mix::{self, RATE, Voice};
use crate::object::{self, Object};
use crate::space::{self, Deferred, Placed};
use crate::sys::{self, Lock};
use crate::tables::Notification;
use crate::*;
use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::sync::Arc;
use alloc::vec::Vec;
use opos_audioclient::Stream;
use opos_winabi::audio::{SAMPLE_F32, StreamFormat};

/// Frames of a pass: what the system's mixer takes every 10 ms.
const PASS: u32 = 480;
/// Frames kept ready for the system's mixer: a program's thread may come
/// two passes late without a gap.
const LEAD: u32 = 3 * PASS;
/// The play cursor's distance to the write cursor, in the stream's frames.
const BEHIND: u64 = 1440;
/// Units of 100 ns the stream runs on after the last sound: most programs
/// play again soon, and starting again costs a pass or two.
const LINGER: u64 = 10_000_000;
/// Milliseconds without a period after which the system's mixer is taken
/// for gone.
const LOST: u32 = 500;

pub static STATE: Lock<State> = Lock::new(State::new());

/// A DirectSound object's part of the state.
pub struct Device {
    pub level: u32,
    window: usize,
    pub listener: Deferred<space::Listener>,
    pub primary: Primary,
}

/// The primary buffer. Nothing is ever mixed in it: it holds the settings
/// of the device, and lives as long.
pub struct Primary {
    /// Null until a program asks for it.
    object: *const Object,
    pub plays: bool,
    pub format: Wave,
    pub volume: i32,
    pub pan: i32,
}

// SAFETY: the object is only touched under the state's lock or through its
// atomics.
unsafe impl Send for Primary {}

impl Device {
    pub fn new() -> Device {
        Device {
            level: 0,
            window: 0,
            listener: Deferred::new(space::Listener::default()),
            primary: Primary { object: core::ptr::null(), plays: false, format: Wave::primary(), volume: 0, pan: 0 },
        }
    }
}

/// A secondary buffer.
pub struct Sound {
    pub device: u32,
    /// DSBCAPS_*.
    pub flags: u32,
    pub wave: Wave,
    pub memory: Arc<Block>,
    pub voice: Voice,
    pub frequency: u32,
    pub volume: i32,
    pub pan: i32,
    pub place: Option<Deferred<space::Buffer>>,
    /// Events for offsets (rising), with the offsets apart for
    /// `Voice::passed`.
    offsets: Vec<u32>,
    events: Vec<usize>,
    /// The event for DSBPN_OFFSETSTOP.
    stop: Option<usize>,
    pub looping: bool,
    /// AcquireResources was called and it has not played since.
    pub acquired: bool,
    /// Play was called, and neither Stop nor the end has come yet.
    pub plays: bool,
}

impl Sound {
    /// Computes the voice's filter: not to be called while the state is held.
    pub fn new(device: u32, flags: u32, wave: Wave, format: mix::Format, memory: Arc<Block>) -> Sound {
        #[cfg(test)]
        assert!(STATE.is_free(), "a sound is built while the state is held");
        Sound {
            device,
            flags,
            frequency: wave.rate(),
            wave,
            voice: Voice::new(format, memory.bytes()),
            memory,
            volume: 0,
            pan: 0,
            place: (flags & DSBCAPS_CTRL3D != 0).then(|| Deferred::new(space::Buffer::default())),
            offsets: Vec::new(),
            events: Vec::new(),
            stop: None,
            looping: false,
            acquired: false,
            plays: false,
        }
    }

    pub fn has(&self, flag: u32) -> bool {
        self.flags & flag != 0
    }

    /// Whether it is heard while another program is in front.
    fn everywhere(&self) -> bool {
        self.has(DSBCAPS_GLOBALFOCUS | DSBCAPS_STICKYFOCUS)
    }

    /// Brings the voice's gains and pitch up to the settings.
    fn settle(&mut self, device: &Device, front: u32) {
        let far = self.has(DSBCAPS_MUTE3DATMAXDISTANCE);
        let placed = self.place.as_ref().map_or(Placed { gains: [1.0; 2], pitch: 1.0 }, |p| space::place(device.listener.now(), p.now(), far));
        let audible = if self.everywhere() || in_front(device.window, front) { 1.0 } else { 0.0 };
        let (own, all) = (mix::pan(self.volume, self.pan), mix::pan(device.primary.volume, device.primary.pan));
        self.voice.set_gains([0, 1].map(|side| own[side] * all[side] * placed.gains[side] * audible));
        self.voice.set_pitch(placed.pitch);
    }

    /// Takes what SetNotificationPositions was given, checked and rising.
    pub fn set_notifications(&mut self, all: &[Notification]) {
        self.stop = all.iter().find(|n| n.offset == DSBPN_OFFSETSTOP).map(|n| n.event);
        let offsets = || all.iter().filter(|n| n.offset != DSBPN_OFFSETSTOP);
        self.offsets = offsets().map(|n| n.offset).collect();
        self.events = offsets().map(|n| n.event).collect();
    }

    /// After a pass: sets the events of the offsets the play cursor moved
    /// over, up to the stream's frame `to`, all of them at the end.
    fn tell(&mut self, to: u64) {
        let over = !self.voice.playing();
        let events = &self.events;
        self.voice.passed(if over { u64::MAX } else { to }, &self.offsets, &mut |k| set(events[k]));
        if over {
            self.ended();
        }
    }

    /// Stop: the play cursor jumps to the write cursor.
    pub fn halt(&mut self) {
        self.acquired = false;
        if self.plays {
            self.voice.stop();
            self.voice.seek(self.voice.taken());
            self.ended();
        }
    }

    fn ended(&mut self) {
        self.plays = false;
        if let Some(event) = self.stop {
            set(event);
        }
    }
}

fn set(event: usize) {
    // SAFETY: a plain call; a handle the program closed gives an error.
    unsafe { sys::SetEvent(event) };
}

/// The process whose window is in front; 0 where there is none.
fn front_process() -> u32 {
    let mut process = 0;
    // SAFETY: plain calls.
    unsafe {
        let window = sys::GetForegroundWindow();
        if window != 0 {
            sys::GetWindowThreadProcessId(window, &mut process);
        }
    }
    process
}

/// Whether a program is in front. One that gave DirectSound the desktop's
/// window, or none yet, has nothing that could be: it counts as if it were.
fn in_front(window: usize, front: u32) -> bool {
    // SAFETY: plain calls.
    let (desktop, own) = unsafe { (sys::GetDesktopWindow(), sys::GetCurrentProcessId()) };
    window == 0 || window == desktop || front == 0 || front == own
}

pub struct State {
    pub devices: BTreeMap<u32, Device>,
    pub sounds: BTreeMap<u32, Box<Sound>>,
    engine: Option<Engine>,
    /// Counts the engines: a thread of an older one ends.
    generation: usize,
    last_key: u32,
}

impl State {
    const fn new() -> State {
        State { devices: BTreeMap::new(), sounds: BTreeMap::new(), engine: None, generation: 0, last_key: 0 }
    }

    /// A key no device and no sound has; never 0.
    fn key(&mut self) -> u32 {
        loop {
            self.last_key = self.last_key.wrapping_add(1).max(1);
            if !self.devices.contains_key(&self.last_key) && !self.sounds.contains_key(&self.last_key) {
                return self.last_key;
            }
        }
    }

    /// Takes in a new device, with the stream if it is the first. `None`:
    /// there is no output to play on.
    pub fn add_device(&mut self) -> Option<u32> {
        if self.engine.is_none() {
            self.generation += 1;
            self.engine = Some(Engine::new(self.generation)?);
        }
        let key = self.key();
        self.devices.insert(key, Device::new());
        Some(key)
    }

    pub fn device(&mut self, key: u32) -> Result<&mut Device, i32> {
        self.devices.get_mut(&key).ok_or(E_INVALIDARG)
    }

    pub fn sound(&mut self, key: u32) -> Result<&mut Sound, i32> {
        self.sounds.get_mut(&key).map(|s| &mut **s).ok_or(E_INVALIDARG)
    }

    pub fn set_level(&mut self, key: u32, window: usize, level: u32) -> Result<(), i32> {
        let device = self.device(key)?;
        (device.window, device.level) = (window, level);
        self.settle_all(key);
        Ok(())
    }

    /// The device's primary buffer, made if it has none. `flags` count only
    /// if nobody holds an interface of it.
    pub fn primary(&mut self, key: u32, flags: u32) -> Result<&Object, i32> {
        let primary = &mut self.device(key)?.primary;
        if primary.object.is_null() {
            primary.object = Object::new(object::Kind::Primary, key, flags);
        }
        // SAFETY: the device keeps it; it is freed under the lock we hold.
        let object = unsafe { &*primary.object };
        if object.idle() {
            object.flags.store(flags, core::sync::atomic::Ordering::Relaxed);
        }
        Ok(object)
    }

    pub fn add_sound(&mut self, sound: Sound) -> u32 {
        let key = self.key();
        self.sounds.insert(key, Box::new(sound));
        self.settle(key);
        key
    }

    /// Forgets a sound; one that played stops.
    pub fn remove_sound(&mut self, key: u32) {
        if let Some(mut sound) = self.sounds.remove(&key) {
            sound.halt();
            sound.memory.abandon(key);
        }
    }

    /// Brings one sound's gains and pitch up to its settings.
    pub fn settle(&mut self, key: u32) {
        if let Some(sound) = self.sounds.get_mut(&key)
            && let Some(device) = self.devices.get(&sound.device)
        {
            sound.settle(device, if sound.everywhere() { 0 } else { front_process() });
        }
    }

    /// The same for all sounds of a device.
    pub fn settle_all(&mut self, key: u32) {
        let front = front_process();
        if let Some(device) = self.devices.get(&key) {
            self.sounds.values_mut().filter(|s| s.device == key).for_each(|s| s.settle(device, front));
        }
    }

    /// A sound's play and write cursor.
    pub fn cursors(&mut self, key: u32) -> Result<(u32, u32), i32> {
        let mixed = self.engine.as_ref().map_or((0, 0), |e| (e.mixed, e.passed));
        let sound = self.sound(key)?;
        let write = sound.voice.taken();
        if !sound.plays {
            return Ok((write, write));
        }
        let mut heard = mixed.0.saturating_sub(BEHIND);
        if sound.has(DSBCAPS_TRUEPLAYPOSITION) {
            // Between the passes the cursor moves with the clock.
            let since = sys::now().saturating_sub(mixed.1) * u64::from(RATE) / 10_000_000;
            heard = heard.saturating_sub(u64::from(PASS)) + since.min(u64::from(PASS));
        }
        Ok((sound.voice.heard(heard).0, write))
    }

    pub fn play(&mut self, key: u32, looping: bool) -> Result<(), i32> {
        let front = front_process();
        self.start();
        let sound = self.sounds.get_mut(&key).ok_or(E_INVALIDARG)?;
        if let Some(device) = self.devices.get(&sound.device) {
            sound.settle(device, front);
        }
        if !sound.plays {
            sound.voice.seek(sound.voice.taken());
        }
        sound.voice.play(looping, self.engine.as_ref().map_or(0, |e| e.mixed));
        sound.looping = looping;
        sound.plays = true;
        Ok(())
    }

    /// The primary buffer keeps the stream running with nothing to play.
    pub fn play_primary(&mut self, key: u32) -> Result<(), i32> {
        self.device(key)?.primary.plays = true;
        self.start();
        Ok(())
    }

    /// Has the stream run, and the thread know it.
    fn start(&mut self) {
        if let Some(engine) = &mut self.engine
            && !engine.running
        {
            engine.start();
            set(engine.wake);
        }
    }

    /// One turn of the thread. Whether the stream is still wanted: else
    /// there is nothing to wait for but the next Play.
    fn pass(&mut self) -> bool {
        let Some(engine) = &mut self.engine else { return false };
        if !engine.running {
            return false;
        }
        engine.fill(&self.devices, &mut self.sounds);
        let time = sys::now();
        if self.sounds.values().any(|s| s.plays) || self.devices.values().any(|d| d.primary.plays) {
            engine.busy = time;
        } else if time.saturating_sub(engine.busy) > LINGER {
            engine.stop();
        }
        engine.running
    }
}

/// Forgets a device with its sounds and its primary buffer; the last one
/// takes the stream and the thread with it.
pub fn remove_device(key: u32) {
    let mut state = STATE.hold();
    let Some(device) = state.devices.remove(&key) else { return };
    let sounds: Vec<u32> = state.sounds.iter().filter(|(_, s)| s.device == key).map(|(&k, _)| k).collect();
    sounds.into_iter().for_each(|k| state.remove_sound(k));
    // SAFETY: with the device gone, whoever still holds the primary buffer
    // frees it with the last reference, which is given up under this lock.
    unsafe {
        if device.primary.object.as_ref().is_some_and(Object::idle) {
            object::free(device.primary.object);
        }
    }
    if state.devices.is_empty()
        && let Some(engine) = state.engine.take()
    {
        set(engine.wake);
    }
}

/// The stream and what its thread knows.
struct Engine {
    stream: Stream,
    /// Set by the stream every period, and by us to have the thread look.
    wake: usize,
    running: bool,
    /// When something last played.
    busy: u64,
    /// Frames mixed so far, and when the last pass was.
    mixed: u64,
    passed: u64,
}

impl Engine {
    fn new(generation: usize) -> Option<Engine> {
        let format = StreamFormat { rate: RATE, channels: 2, mask: 0, sample: SAMPLE_F32, ring: 2 * LEAD, flags: 0, session: [0; 16] };
        let stream = Stream::open(&format).ok()?;
        // SAFETY: plain calls; the handles are ours. The thread holds a
        // reference to this DLL, so that FreeLibrary cannot take the code
        // from under it, and closes `wake` when it ends.
        unsafe {
            let wake = sys::CreateEventW(0, 0, 0, core::ptr::null());
            if wake == 0 {
                return None;
            }
            let mut module = 0;
            let address = thread as unsafe extern "system" fn(usize) -> u32;
            sys::GetModuleHandleExW(sys::FROM_ADDRESS, address as *const u16, &mut module);
            let start = Box::into_raw(Box::new(Start { generation, wake, module }));
            let handle = if stream.set_event(wake).is_ok() { sys::CreateThread(0, 0, thread, start as usize, 0, core::ptr::null_mut()) } else { 0 };
            if handle == 0 {
                drop(Box::from_raw(start));
                sys::FreeLibrary(module);
                sys::CloseHandle(wake);
                return None;
            }
            sys::SetThreadPriority(handle, sys::TIME_CRITICAL);
            sys::CloseHandle(handle);
            Some(Engine { stream, wake, running: false, busy: 0, mixed: 0, passed: 0 })
        }
    }

    /// Mixes until [`LEAD`] frames are ready.
    fn fill(&mut self, devices: &BTreeMap<u32, Device>, sounds: &mut BTreeMap<u32, Box<Sound>>) {
        let due = LEAD.saturating_sub(self.stream.padding());
        if due == 0 {
            return;
        }
        let mut mix = [0.0; 2 * LEAD as usize];
        let mix = &mut mix[..2 * due as usize];
        self.mix(devices, sounds, mix);
        self.write(mix);
    }

    /// Hands frames to the system's mixer; the caller saw that they fit.
    fn write(&mut self, samples: &[f32]) {
        let frames = samples.len() as u32 / 2;
        let (first, second) = self.stream.space(frames);
        let parts: [*mut [u8]; 2] = [first, second];
        let mut samples = samples.iter();
        for part in parts {
            // SAFETY: room in the ring, ours alone until `commit`.
            let bytes = unsafe { &mut *part };
            for (bytes, sample) in bytes.chunks_exact_mut(4).zip(&mut samples) {
                bytes.copy_from_slice(&sample.to_le_bytes());
            }
        }
        self.stream.commit(frames);
    }

    /// One pass: the next frames of every sound that plays.
    fn mix(&mut self, devices: &BTreeMap<u32, Device>, sounds: &mut BTreeMap<u32, Box<Sound>>, out: &mut [f32]) {
        let at = self.mixed;
        self.mixed += out.len() as u64 / 2;
        self.passed = sys::now();
        let mut front = None;
        for sound in sounds.values_mut().filter(|s| s.plays) {
            if !sound.everywhere()
                && let Some(device) = devices.get(&sound.device)
            {
                sound.settle(device, *front.get_or_insert_with(front_process));
            }
            sound.voice.mix(&*sound.memory, at, out);
            sound.tell(self.mixed.saturating_sub(BEHIND));
        }
    }

    /// Starts the stream with silence in front of the first pass, so that
    /// the passes come at the stream's pace from the first one on.
    fn start(&mut self) {
        let silence = (LEAD - PASS).saturating_sub(self.stream.padding());
        self.write(&[0.0; 2 * LEAD as usize][..2 * silence as usize]);
        self.mixed += u64::from(silence);
        self.busy = sys::now();
        self.passed = self.busy;
        // Without the system's mixer `lost` keeps time, and tries again.
        let _ = self.stream.start();
        self.running = true;
    }

    fn stop(&mut self) {
        let _ = self.stream.stop();
        self.running = false;
    }

    /// No period came for [`LOST`] milliseconds: the system's mixer is gone.
    /// The sounds go on unheard, so that a program that waits for the end of
    /// one does not wait for ever, and the stream is started again.
    fn lost(&mut self, devices: &BTreeMap<u32, Device>, sounds: &mut BTreeMap<u32, Box<Sound>>) {
        for _ in 0..RATE * LOST / 1000 / PASS {
            self.mix(devices, sounds, &mut [0.0; 2 * PASS as usize]);
        }
        let _ = self.stream.start();
    }
}

/// What the thread is given.
struct Start {
    generation: usize,
    wake: usize,
    module: usize,
}

unsafe extern "system" fn thread(start: usize) -> u32 {
    // SAFETY: made by `Engine::new` for this thread alone.
    let Start { generation, wake, module } = *unsafe { Box::from_raw(start as *mut Start) };
    let mut wanted = false;
    loop {
        // SAFETY: the event is this thread's to close.
        let woken = unsafe { sys::WaitForSingleObject(wake, if wanted { LOST } else { sys::INFINITE }) };
        let mut state = STATE.hold();
        if state.generation != generation {
            break;
        }
        let State { devices, sounds, engine: Some(engine), .. } = &mut *state else { break };
        if woken == sys::WAIT_TIMEOUT {
            engine.lost(devices, sounds);
        }
        wanted = state.pass();
    }
    // SAFETY: nobody else uses the event now; the DLL's reference taken for
    // this thread is given back as the thread ends.
    unsafe {
        sys::CloseHandle(wake);
        sys::FreeLibraryAndExitThread(module, 0)
    }
}
