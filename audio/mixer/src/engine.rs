//! The pass: which periods are due, the mix, the device's buffer, and who
//! is to blame for a period that was missed.
//!
//! The device repeats a buffer of [`PERIODS`] periods for ever. Periods are
//! counted from its start; period `n` lies at `n % PERIODS`. While the
//! device plays period `p` the mixer keeps everything before `p + AHEAD`
//! filled, and the rest of the buffer silent, so that a late mixer is heard
//! as silence and not as old sound.

use crate::faults::{By, Faults};
use crate::list::List;
use crate::voice::{BLOCK, Scratch, peak};
use crate::{PERIOD_TIME, level, memory};
use alloc::boxed::Box;
use opos_audio::{Matrix, Ramp, Sample, from_f32};
use opos_winabi::audio::{AHEAD, BITS_16, BITS_24, BITS_32, MAX_STREAMS, Mixed, OutputNow, PERIOD, PERIODS, StreamDone};

const FRAMES: u64 = PERIOD as u64;

/// The device's cyclic buffer: `PERIODS` periods of stereo frames.
pub struct Device {
    base: *mut u8,
    /// Bytes of a frame.
    frame: usize,
    bits: u32,
}

// SAFETY: a plain buffer that only its owner writes.
unsafe impl Send for Device {}

impl Device {
    /// None if `bits` is not one BITS_*, or `bytes` too few for the buffer.
    ///
    /// # Safety
    /// `bytes` bytes from `base` are writable, by this program alone, until
    /// the engine gets another device or none.
    pub unsafe fn new(base: *mut u8, bytes: usize, bits: u32) -> Option<Device> {
        let frame = match bits {
            BITS_16 => 4,
            BITS_24 | BITS_32 => 8,
            _ => return None,
        };
        (bytes >= frame * (PERIOD * PERIODS) as usize).then_some(Device { base, frame, bits })
    }

    fn put(&mut self, chunk: u64, data: &[u8]) {
        let period = self.frame * PERIOD as usize;
        assert!(data.len() == period);
        // SAFETY: inside the buffer (`new` checked its size); nobody else
        // writes it, and the card only reads it.
        unsafe { core::ptr::copy_nonoverlapping(data.as_ptr(), self.base.add((chunk % u64::from(PERIODS)) as usize * period), period) }
    }
}

/// What a pass did.
pub struct Report<'a> {
    pub mixed: Mixed,
    pub dones: &'a [StreamDone],
    /// Whether a stream runs.
    pub busy: bool,
}

pub struct Engine {
    device: Option<Device>,
    scratch: Scratch,
    /// One voice's period, the sum of them all, and that with the master
    /// volume.
    own: Box<[f32]>,
    sum: Box<[f32]>,
    out: Box<[f32]>,
    bytes: Box<[u8]>,
    dones: Box<[StreamDone]>,
    /// Periods filled, and the periods up to which the buffer is silent
    /// beyond them.
    filled: u64,
    silent: u64,
    /// The device runs: before, no period can be missed.
    started: bool,
    /// Its late interrupts, as last told.
    late: u32,
    /// The master volume last used.
    master: Option<f32>,
    faults: Faults,
}

impl Default for Engine {
    fn default() -> Engine {
        Engine::new()
    }
}

impl Engine {
    pub fn new() -> Engine {
        let none = StreamDone { played: 0, starved: 0, id: 0, epoch: 0, peak: [0.0; 2] };
        Engine {
            device: None,
            scratch: Scratch::new(),
            own: memory(BLOCK * 2, 0.0),
            sum: memory(BLOCK * 2, 0.0),
            out: memory(BLOCK * 2, 0.0),
            bytes: memory(BLOCK * 8, 0),
            dones: memory(MAX_STREAMS, none),
            filled: 0,
            silent: 0,
            started: false,
            late: 0,
            master: None,
            faults: Faults::new(),
        }
    }

    /// Plays on `device`, freshly opened and silent, from now on. The next
    /// pass fills its first periods and must come before it starts.
    pub fn open(&mut self, device: Device) {
        self.device = Some(device);
        (self.filled, self.silent) = (0, u64::from(PERIODS));
        (self.started, self.late) = (false, 0);
        self.master = None;
        self.faults.clear();
    }

    /// The device has been started.
    pub fn started(&mut self) {
        self.started = true;
    }

    /// What went wrong since the device was opened.
    pub fn faults(&self) -> &Faults {
        &self.faults
    }

    /// The device's buffer is no longer ours.
    pub fn close(&mut self) {
        self.device = None;
    }

    /// Mixes what is due at `now`. `clock` tells when the mixing was done.
    ///
    /// The voices of `list` belong to this engine: only the mixing thread
    /// passes them, and to one engine.
    pub fn pass(&mut self, list: &List, now: &OutputNow, clock: impl FnOnce() -> u64) -> Report<'_> {
        let playing = now.periods.max(now.position / FRAMES);
        let missed = if self.started { (playing + 1).saturating_sub(self.filled) } else { 0 };
        let first = self.filled + missed;
        let end = (playing + u64::from(AHEAD)).max(first);

        let entries = self.begin(list);
        let mut loudest = [0.0f32; 2];
        for chunk in first..end {
            let p = self.period(list, entries, chunk);
            loudest = [loudest[0].max(p[0]), loudest[1].max(p[1])];
        }
        // Where silence is heard, if anything was missed.
        let gap = if missed > 0 { (self.filled, first - 1) } else { (playing, playing) };
        self.filled = end;
        self.clear(playing);

        // When the device comes to the start of a period.
        let at = |period: u64| i128::from(now.time) + (i128::from(period * FRAMES) - i128::from(now.position)) * i128::from(PERIOD_TIME) / i128::from(FRAMES);
        // An interrupt that is still to come will be counted when it does.
        let host = now.late.wrapping_sub(core::mem::replace(&mut self.late, now.late));
        let own = missed.saturating_sub(u64::from(host) + (playing - now.periods));
        // The first period written may have begun while it was mixed. After
        // an interrupt that came late, and counts as the host's already, it
        // is ours only if it took the whole period one in time leaves.
        let done = clock();
        let slow = self.started && end > first && i128::from(done) > at(first) && (host == 0 || done.saturating_sub(now.period_time) >= PERIOD_TIME);
        self.faults.add(By::Host, gap.0, gap.1, host.into());
        self.faults.add(By::Own, gap.0, gap.1, own + u64::from(slow));
        let mixed = Mixed { time: at(end).max(0) as u64, peak: loudest, late_host: host, late_own: own as u32 + u32::from(slow), ..self.nothing(list, entries) };
        self.report(list, mixed)
    }

    /// Takes `list` without a device: nothing is mixed, but the kernel must
    /// hear that the list is in use.
    pub fn idle(&mut self, list: &List, time: u64) -> Report<'_> {
        let entries = self.begin(list);
        let mixed = Mixed { time, ..self.nothing(list, entries) };
        self.report(list, mixed)
    }

    /// Tells every voice what the list says of it; how many there are.
    fn begin(&mut self, list: &List) -> usize {
        let count = list.entries.len().min(self.dones.len());
        for e in &list.entries[..count] {
            // SAFETY: this is the mixing thread; one state at a time.
            e.voice.begin(unsafe { e.voice.state() }, e.epoch, e.running, &e.volume, &e.session);
        }
        count
    }

    fn nothing(&self, list: &List, count: usize) -> Mixed {
        Mixed { time: 0, peak: [0.0; 2], late_host: 0, late_own: 0, count: count as u32, serial: list.serial }
    }

    fn report(&mut self, list: &List, mixed: Mixed) -> Report<'_> {
        let count = mixed.count as usize;
        for (e, d) in list.entries[..count].iter().zip(self.dones.iter_mut()) {
            // SAFETY: this is the mixing thread; one state at a time.
            *d = e.voice.done(unsafe { e.voice.state() }, e.id, e.epoch);
        }
        Report { mixed, dones: &self.dones[..count], busy: list.running() }
    }

    /// Mixes period `chunk` of the first `count` streams; its peaks.
    fn period(&mut self, list: &List, count: usize, chunk: u64) -> [f32; 2] {
        let entries = &list.entries[..count];
        self.sum.fill(0.0);
        for e in entries.iter().filter(|e| e.running && !e.voice.loopback()) {
            self.own.fill(0.0);
            // SAFETY: this is the mixing thread; one state at a time.
            let s = unsafe { e.voice.state() };
            let starved = e.voice.starved(s);
            if e.voice.mix(s, &mut self.scratch, &e.volume, &e.session, &mut self.own) {
                self.sum.iter_mut().zip(&self.own).for_each(|(s, x)| *s += x);
            }
            self.faults.add(By::Stream(e.id), chunk, chunk, e.voice.starved(s).saturating_sub(starved));
        }
        for e in entries.iter().filter(|e| e.running && e.voice.loopback()) {
            // SAFETY: as above.
            e.voice.record(unsafe { e.voice.state() }, &mut self.scratch, &self.sum);
        }
        let to = level(&list.master);
        let from = self.master.replace(to).unwrap_or(to);
        self.out.fill(0.0);
        EVEN.mix(Ramp { from, to }, &self.sum, &mut self.out);
        if let Some(d) = &mut self.device {
            let bytes = &mut self.bytes[..d.frame * BLOCK];
            to_device(d.bits, &self.out, bytes);
            d.put(chunk, bytes);
        }
        peak(&self.out)
    }

    /// Silences what the device has played, once for each period.
    fn clear(&mut self, playing: u64) {
        let end = playing + u64::from(PERIODS);
        if let Some(d) = &mut self.device {
            self.bytes.fill(0);
            for chunk in self.silent.max(self.filled)..end {
                d.put(chunk, &self.bytes[..d.frame * BLOCK]);
            }
        }
        self.silent = self.silent.max(end);
    }
}

/// Stereo as it is.
const EVEN: Matrix = Matrix { from: 2, to: 2, gains: [[1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]] };

/// The mix as the device's integers: the one conversion.
fn to_device(bits: u32, samples: &[f32], out: &mut [u8]) {
    match bits {
        BITS_16 => from_f32(Sample::I16, samples, out),
        BITS_32 => from_f32(Sample::I32, samples, out),
        _ => {
            // 24 bits in the upper three bytes of four, spread from the back.
            let packed = samples.len() * 3;
            from_f32(Sample::I24, samples, &mut out[..packed]);
            for i in (0..samples.len()).rev() {
                let v = [0, out[i * 3], out[i * 3 + 1], out[i * 3 + 2]];
                out[i * 4..i * 4 + 4].copy_from_slice(&v);
            }
        }
    }
}
