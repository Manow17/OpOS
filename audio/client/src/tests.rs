//! The library on the host. Windows has no `\Device\Audio`, so a stream's
//! other side is the tests' own here; the kernel's is tested in OpOS.

use super::*;
use opos_winabi::audio::{RING_DATA, RUNNING, Ring, SAMPLE_F32, SAMPLE_I16, STOPPED};
use opos_winabi::plain::Plain;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use std::vec::Vec;

/// No test needs a small part of this, however busy the PC is.
const PATIENCE: Duration = Duration::from_secs(30);

fn format(ring: u32) -> StreamFormat {
    StreamFormat { rate: 48_000, channels: 2, mask: 0, sample: SAMPLE_I16, ring, flags: 0, session: [0; 16] }
}

fn loopback(ring: u32) -> StreamFormat {
    StreamFormat { sample: SAMPLE_F32, flags: LOOPBACK, ..format(ring) }
}

/// A stream's other side as a test wants it: a ring in plain memory, what
/// the kernel says of it, and a mixer that moves when it is told to.
struct Fake {
    view: View,
    memory: Box<[AtomicU64]>,
    /// Bytes of a frame.
    frame: usize,
    ring: u32,
    info: Mutex<StreamInfo>,
    volume: Mutex<[f32; MAX_CHANNELS]>,
    /// Runs once, when `info` has its answer and its caller not yet.
    meanwhile: Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

impl Fake {
    /// A stopped stream of `f` (two channels) and its other side.
    fn stream(f: &StreamFormat) -> (Arc<Stream>, Arc<Fake>) {
        let frame = if f.sample == SAMPLE_F32 { 8 } else { 4 };
        let memory: Box<[AtomicU64]> = (0..(RING_DATA + f.ring as usize * frame).div_ceil(8)).map(|_| AtomicU64::new(0)).collect();
        // SAFETY: that much memory, aligned, for as long as the view.
        let view = unsafe { View::new(memory.as_ptr().cast_mut().cast(), f.ring, frame, is_loopback(f)) };
        let fake = Arc::new(Fake {
            view,
            memory,
            frame,
            ring: f.ring,
            info: Mutex::new(StreamInfo::zeroed()),
            volume: Mutex::new([-1.0; MAX_CHANNELS]),
            meanwhile: Mutex::new(None),
        });
        let stream = Stream { side: Box::new(fake.clone()), rate: f.rate, furthest: AtomicU64::new(0) };
        (Arc::new(stream), fake)
    }

    fn counters(&self) -> &Ring {
        // SAFETY: the start of the memory, which is longer; two counters.
        unsafe { &*self.memory.as_ptr().cast::<Ring>() }
    }

    /// Where frame `n` of the stream lies.
    fn at(&self, n: u64) -> *mut u8 {
        let k = (n % u64::from(self.ring)) as usize;
        // SAFETY: a frame of the ring.
        unsafe { self.memory.as_ptr().cast_mut().cast::<u8>().add(RING_DATA + k * self.frame) }
    }

    /// The mixer takes up to `frames` frames: their bytes.
    fn take(&self, frames: u64) -> Vec<u8> {
        let c = self.counters();
        let read = c.read.load(Ordering::Relaxed);
        let end = c.written.load(Ordering::Acquire).min(read + frames);
        // SAFETY: frames that were committed are the mixer's.
        let bytes = (read..end).flat_map(|n| unsafe { core::slice::from_raw_parts(self.at(n), self.frame) }.to_vec()).collect();
        c.read.store(end, Ordering::Release);
        self.info.lock().unwrap().played += end - read;
        bytes
    }

    /// Loopback: the mixer gives as many frames as `bytes` has, for which
    /// there is room.
    fn give(&self, bytes: &[u8]) {
        let c = self.counters();
        let mut written = c.written.load(Ordering::Relaxed);
        for frame in bytes.chunks_exact(self.frame) {
            // SAFETY: a free frame of the ring.
            unsafe { self.at(written).copy_from_nonoverlapping(frame.as_ptr(), frame.len()) };
            written += 1;
        }
        c.written.store(written, Ordering::Release);
    }
}

impl StreamSide for Arc<Fake> {
    fn view(&self) -> &View {
        &self.view
    }

    fn set_event(&self, _event: usize) -> Result<(), i32> {
        Ok(())
    }

    fn start(&self) -> Result<(), i32> {
        self.info.lock().unwrap().state = RUNNING;
        Ok(())
    }

    fn stop(&self) -> Result<(), i32> {
        self.info.lock().unwrap().state = STOPPED;
        Ok(())
    }

    fn reset(&self) -> Result<(), i32> {
        let mut info = self.info.lock().unwrap();
        if info.state == RUNNING {
            return Err(status::INVALID_DEVICE_STATE);
        }
        *info = StreamInfo::zeroed();
        Ok(())
    }

    fn set_volume(&self, channels: &[f32; MAX_CHANNELS]) -> Result<(), i32> {
        *self.volume.lock().unwrap() = *channels;
        Ok(())
    }

    fn info(&self) -> Result<StreamInfo, i32> {
        let info = *self.info.lock().unwrap();
        let meanwhile = self.meanwhile.lock().unwrap().take();
        if let Some(f) = meanwhile {
            f();
        }
        Ok(info)
    }
}

/// Fills up to `most` frames of 4 bytes, numbered from `first` on; how many
/// there was room for.
fn fill(s: &Stream, first: u32, most: u32) -> u32 {
    let (a, b) = s.space(most);
    // SAFETY: the stream's room, and only one thread of a test fills.
    let (a, b) = unsafe { (&mut *a, &mut *b) };
    let mut n = 0;
    for frame in a.chunks_exact_mut(4).chain(b.chunks_exact_mut(4)) {
        frame.copy_from_slice(&(first + n).to_le_bytes());
        n += 1;
    }
    s.commit(n);
    n
}

/// The numbers in frames of 4 bytes.
fn numbers(bytes: &[u8]) -> Vec<u32> {
    bytes.chunks_exact(4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect()
}

#[test]
fn space_wraps_and_commit_is_bounded() {
    let (s, mixer) = Fake::stream(&format(1000));
    assert_eq!(s.space(300).0.len(), 1200);
    assert_eq!(s.padding(), 0, "nothing is there before commit");
    assert_eq!(fill(&s, 0, 300), 300);
    assert_eq!(fill(&s, 300, u32::MAX), 700);
    s.commit(2000);
    assert_eq!(s.padding(), 1000);
    assert_eq!(s.space(1).0.len(), 0);

    // What was taken is free again, up to the end of the ring or around it.
    assert_eq!(numbers(&mixer.take(400)), (0..400).collect::<Vec<_>>());
    assert_eq!(s.padding(), 600);
    let (a, b) = s.space(u32::MAX);
    assert_eq!((a.len(), b.len()), (400 * 4, 0));
    assert_eq!(fill(&s, 1000, 100), 100);
    assert_eq!(numbers(&mixer.take(u64::from(u32::MAX))), (400..1100).collect::<Vec<_>>());
    let (a, b) = s.space(1000);
    assert_eq!((a.len(), b.len()), (900 * 4, 100 * 4));
    assert_eq!(fill(&s, 1100, 1000), 1000);
    assert_eq!(numbers(&mixer.take(1000)), (1100..2100).collect::<Vec<_>>());
    assert!(s.ready().0.is_empty() && s.ready().1.is_empty(), "nothing to read of a stream that plays");
}

#[test]
fn stop_and_reset() {
    let (s, mixer) = Fake::stream(&format(1000));
    fill(&s, 0, 1000);
    s.start().unwrap();
    mixer.take(400);
    assert_eq!(s.reset(), Err(status::INVALID_DEVICE_STATE));
    assert_eq!((s.padding(), s.position().frames), (600, 400), "a refused reset changes nothing");
    s.stop().unwrap();
    assert_eq!((s.padding(), s.position().frames), (600, 400));
    s.reset().unwrap();
    assert_eq!((s.padding(), s.position().frames), (0, 0));
    assert_eq!(s.space(u32::MAX).0.len(), 1000 * 4, "in one part again");
    // And it plays on.
    fill(&s, 7, 10);
    s.start().unwrap();
    assert_eq!(numbers(&mixer.take(480)), (7..17).collect::<Vec<_>>());
    assert_eq!(s.position().frames, 10);
}

#[test]
fn a_loopback_stream_is_read_in_order() {
    let (s, mixer) = Fake::stream(&loopback(1000));
    assert!(s.space(10).0.is_empty(), "nothing to fill");
    s.commit(10);
    assert_eq!(s.padding(), 0);
    let sound: Vec<u8> = (0..1900 * 8).map(|i| (i % 251) as u8).collect();
    let ready = || {
        let (a, b) = s.ready();
        // SAFETY: filled, and nothing else reads this stream.
        unsafe { (a.len(), b.len(), [&*a, &*b].concat()) }
    };
    mixer.give(&sound[..1000 * 8]);
    assert!(ready() == (1000 * 8, 0, sound[..1000 * 8].to_vec()));
    s.consume(900);
    assert_eq!(s.padding(), 100);
    mixer.give(&sound[1000 * 8..]);
    assert!(ready() == (100 * 8, 900 * 8, sound[900 * 8..].to_vec()));
    s.consume(u32::MAX);
    assert_eq!((s.padding(), ready().0), (0, 0), "no more than there is");
}

/// The program fills, the mixer takes, and a third thread asks: every frame
/// arrives once and in its place, and the position never goes back.
#[test]
fn three_threads_one_stream() {
    const FRAMES: u32 = 200_000;
    let (s, mixer) = Fake::stream(&format(960));
    let start = Instant::now();
    let (s, mixer) = (&*s, &*mixer);
    let taken = std::thread::scope(|t| {
        t.spawn(move || {
            let mut n = 0;
            while n < FRAMES {
                assert!(start.elapsed() < PATIENCE, "{n} frames filled");
                n += fill(s, n, FRAMES - n);
                std::thread::yield_now();
            }
        });
        let taker = t.spawn(move || {
            let mut taken = Vec::new();
            while taken.len() < FRAMES as usize {
                assert!(start.elapsed() < PATIENCE, "{} frames taken", taken.len());
                taken.extend(numbers(&mixer.take(480)));
                std::thread::yield_now();
            }
            taken
        });
        let mut last = s.position();
        while !taker.is_finished() {
            let p = s.position();
            assert!(p.frames >= last.frames && p.time >= last.time, "a position never goes back");
            assert!(s.padding() <= 960);
            last = p;
        }
        taker.join().unwrap()
    });
    assert!(taken.iter().copied().eq(0..FRAMES));
    assert_eq!((s.position().frames, s.padding()), (u64::from(FRAMES), 0));
}

#[test]
fn volumes_are_cleaned_and_checked() {
    let (s, mixer) = Fake::stream(&format(480));
    s.set_volume(&[f32::NAN, 7.0, 0.5]).unwrap();
    assert_eq!(*mixer.volume.lock().unwrap(), [0.0, 1.0, 0.5, 1.0, 1.0, 1.0, 1.0, 1.0]);
    assert_eq!(s.set_volume(&[0.0; 9]), Err(status::INVALID_PARAMETER));
    assert_eq!(mixer.volume.lock().unwrap()[2], 0.5, "a refused one changes nothing");
    s.set_volume(&[]).unwrap();
    assert_eq!(*mixer.volume.lock().unwrap(), [1.0; 8]);
    assert_eq!([f32::NAN, -1.0, 0.25, 2.0, f32::INFINITY].map(unit), [0.0, 0.0, 0.25, 1.0, 1.0]);
    let level = clean(Level { volume: f32::NAN, muted: 7 });
    assert_eq!((level.volume, level.muted), (0.0, 1));
}

#[test]
fn a_slider_and_its_factor() {
    assert_eq!([0.0, 0.5, 1.0, 7.0, f32::NAN].map(factor), [0.0, 0.25, 1.0, 1.0, 0.0]);
    assert_eq!([0.0, 0.25, 1.0, 7.0, f32::NAN].map(slider), [0.0, 0.5, 1.0, 1.0, 0.0]);
    // Every place a person can choose comes back as it was.
    for percent in 0..=100 {
        let place = percent as f32 / 100.0;
        assert_eq!((slider(factor(place)) * 100.0).round() as i32, percent);
    }
}

#[test]
fn a_position_is_what_was_mixed_less_what_is_to_come() {
    let i = StreamInfo { played: 4_800, time: 1_000_000, starved: 0, state: RUNNING, reserved: 0 };
    let at = |now| heard(&i, 48_000, now);
    assert_eq!([at(1_000_000), at(950_000), at(800_000)], [4_800, 4_560, 3_840]);
    assert_eq!([at(999_999), at(u64::MAX)], [4_799, 4_800], "never beyond it");
    assert_eq!([heard(&i, 200_000, 0), heard(&StreamInfo { time: u64::MAX, ..i }, 200_000, 0)], [0, 0], "nor below 0");
}

/// A sound at a rate of its own, whose last frame is heard 30 ms from now:
/// the position is where the clock says at every moment, and then stays.
#[test]
fn a_position_moves_with_the_clock_to_the_end() {
    let (s, mixer) = Fake::stream(&StreamFormat { rate: 11_025, ..format(480) });
    let info = StreamInfo { played: 480, time: nt::now() + 300_000, starved: 0, state: RUNNING, reserved: 0 };
    *mixer.info.lock().unwrap() = info;
    let start = Instant::now();
    loop {
        let p = s.position();
        assert_eq!(p.frames, heard(&info, 11_025, p.time));
        if p.frames == 480 {
            break;
        }
        assert!(start.elapsed() < PATIENCE, "{} of 480 frames", p.frames);
    }
    assert!(nt::now() >= info.time);
    // Another mixer that is later with it takes nothing back.
    mixer.info.lock().unwrap().time = nt::now() + 1_000_000_000;
    assert_eq!(s.position().frames, 480);
}

/// One thread asks for the position while another resets the stream: what
/// the first was told before counts no more.
#[test]
fn a_reset_is_not_undone() {
    let (s, mixer) = Fake::stream(&format(480));
    mixer.info.lock().unwrap().played = 1_000;
    assert_eq!(s.position().frames, 1_000);
    let other = s.clone();
    *mixer.meanwhile.lock().unwrap() = Some(Box::new(move || other.reset().unwrap()));
    assert_eq!(s.position().frames, 0, "overtaken by the reset");
    assert_eq!(s.position().frames, 0, "and after it");
    mixer.info.lock().unwrap().played = 10;
    assert_eq!(s.position().frames, 10);
    // As many resets as are told apart, and one more.
    for _ in 0..=1 << 16 {
        s.reset().unwrap();
    }
    assert_eq!(s.position().frames, 0);
    mixer.info.lock().unwrap().played = 20;
    assert_eq!(s.position().frames, 20);
}

/// DLLs keep both in objects that any thread may use.
#[test]
fn both_are_any_threads() {
    fn shared<T: Send + Sync>() {}
    shared::<Stream>();
    shared::<Control>();
}
