//! The library on the host. Windows has no `\Device\Audio`, so these run on
//! the stand-in; the device's side is tested in OpOS.

use super::*;
use crate::nt::Handle;
use opos_winabi::audio::{DEFAULT, KIND_NULL, RING_DATA, RUNNING, SAMPLE_F32, SAMPLE_I16, SAMPLE_I24, STOPPED};
use opos_winabi::plain::Plain;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use std::vec;
use std::vec::Vec;

/// One test at a time: they share the volumes, and some keep time.
fn alone() -> MutexGuard<'static, ()> {
    static ALONE: Mutex<()> = Mutex::new(());
    ALONE.lock().unwrap_or_else(PoisonError::into_inner)
}

fn format(ring: u32) -> StreamFormat {
    StreamFormat { rate: 48_000, channels: 2, mask: 0, sample: SAMPLE_I16, ring, flags: 0, session: [0; 16] }
}

fn loopback(ring: u32) -> StreamFormat {
    StreamFormat { sample: SAMPLE_F32, flags: LOOPBACK, ..format(ring) }
}

fn sleep(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}

/// A stream's other side as a test wants it: a ring in plain memory, and what
/// the kernel says of it.
struct Fake {
    view: View,
    _memory: Box<[AtomicU64]>,
    info: Mutex<StreamInfo>,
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
        let fake = Arc::new(Fake { view, _memory: memory, info: Mutex::new(StreamInfo::zeroed()), meanwhile: Mutex::new(None) });
        let stream = Stream { side: Box::new(fake.clone()), rate: f.rate, furthest: AtomicU64::new(0) };
        (Arc::new(stream), fake)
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

    fn set_volume(&self, _channels: &[f32; MAX_CHANNELS]) -> Result<(), i32> {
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

/// Waits until `done`, for at most five seconds.
fn until(what: &str, mut done: impl FnMut() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(5), "{what}");
        sleep(2);
    }
}

/// Fills all the room there is; how many frames that was.
fn fill(s: &Stream, frame: usize) -> u32 {
    let (a, b) = s.space(u32::MAX);
    // SAFETY: the stream's room, and only one thread of a test fills.
    unsafe {
        (*a).fill(0);
        (*b).fill(0);
    }
    let n = ((a.len() + b.len()) / frame) as u32;
    s.commit(n);
    n
}

#[test]
fn formats_are_checked() {
    let _g = alone();
    let good = format(480);
    let bad = [
        StreamFormat { rate: 999, ..good },
        StreamFormat { rate: 200_001, ..good },
        StreamFormat { channels: 0, ..good },
        StreamFormat { channels: 9, ..good },
        StreamFormat { mask: 1 << 18, ..good },
        StreamFormat { sample: 0, ..good },
        StreamFormat { sample: 6, ..good },
        StreamFormat { ring: 0, ..good },
        StreamFormat { ring: (4 << 20) / 4 + 1, ..good },
        StreamFormat { ring: u32::MAX, channels: 8, ..good },
        StreamFormat { flags: 2, ..good },
        StreamFormat { flags: LOOPBACK, ..good },
        StreamFormat { rate: 44_100, ..loopback(480) },
    ];
    for (k, f) in bad.iter().enumerate() {
        assert_eq!(Stream::open(f).err(), Some(status::INVALID_PARAMETER), "format {k}");
    }
    for f in [good, format((4 << 20) / 4), StreamFormat { channels: 5, sample: SAMPLE_I24, ring: 7, ..good }, loopback(1)] {
        assert!(Stream::open(&f).is_ok());
    }
}

#[test]
fn space_wraps_and_commit_is_bounded() {
    let _g = alone();
    let s = Stream::open(&format(1000)).unwrap();
    assert_eq!(s.space(300).0.len(), 1200);
    assert_eq!(s.padding(), 0, "nothing is there before commit");
    s.commit(300);
    s.commit(2000);
    assert_eq!(s.padding(), 1000);
    assert_eq!(s.space(1).0.len(), 0);

    // Drain some, stop, and the room is in two parts or one.
    s.start().unwrap();
    until("frames are taken", || s.padding() < 1000);
    s.stop().unwrap();
    let free = 1000 - s.padding();
    let (a, b) = s.space(u32::MAX);
    assert_eq!(a.len() + b.len(), free as usize * 4);
    s.commit(free);
    s.start().unwrap();
    until("the ring runs empty", || s.padding() == 0);
    s.stop().unwrap();
    let start = (1000 + free) % 1000;
    let (a, b) = s.space(1000);
    assert_eq!((a.len() as u32 / 4, b.len() as u32 / 4), (1000 - start, start));
    assert!(s.ready().0.is_empty() && s.ready().1.is_empty(), "nothing to read of a stream that plays");
}

#[test]
fn takes_frames_at_the_clocks_pace() {
    let _g = alone();
    for rate in [48_000, 11_025] {
        let s = Stream::open(&StreamFormat { rate, ..format(rate) }).unwrap();
        fill(&s, 4);
        let from = nt::now();
        s.start().unwrap();
        sleep(300);
        s.stop().unwrap();
        let now = nt::now();
        let most = (now - from) * u64::from(rate) / 10_000_000;
        let i = s.info().unwrap();
        assert!(i.played <= most && i.played > most / 3, "{} of {most} frames", i.played);
        assert_eq!((i.state, i.starved, i.played), (STOPPED, 0, u64::from(rate - s.padding())));
        // The last of them is heard two periods after it was taken.
        assert!(i.time > from + 2 * 100_000 && i.time <= now + 2 * 100_000);
        assert!(s.position().frames <= i.played);
        until("all of it is heard", || s.position().frames == i.played);
        assert!(nt::now() >= i.time);
    }
}

#[test]
fn an_empty_ring_starves_and_sets_its_event() {
    let _g = alone();
    let s = Stream::open(&format(100)).unwrap();
    fill(&s, 4);
    let event = Handle::new_event().unwrap();
    s.set_event(event.raw()).unwrap();
    s.start().unwrap();
    let start = Instant::now();
    for _ in 0..5 {
        event.wait(5_000);
    }
    assert!(start.elapsed() >= Duration::from_millis(30) && start.elapsed() < Duration::from_secs(5));
    let i = s.info().unwrap();
    assert_eq!((i.played, i.state), (100, RUNNING));
    assert!(i.starved >= 4 * 480 - 100);
    s.set_event(0).unwrap();
    assert!(s.set_event(0x7FFF_FFF0).is_err());
}

#[test]
fn stop_and_reset() {
    let _g = alone();
    let s = Stream::open(&format(48_000)).unwrap();
    fill(&s, 4);
    s.start().unwrap();
    s.start().unwrap();
    assert_eq!(s.reset(), Err(status::INVALID_DEVICE_STATE));
    until("something is played", || s.position().frames > 0);
    s.stop().unwrap();
    s.stop().unwrap();
    let (padding, played) = (s.padding(), s.info().unwrap().played);
    sleep(40);
    assert_eq!((s.padding(), s.position().frames), (padding, played), "what was taken is heard, and no more");
    s.reset().unwrap();
    assert_eq!((s.padding(), s.position().frames), (0, 0));
    assert_eq!(s.space(u32::MAX).0.len(), 48_000 * 4, "in one part again");
    // And it plays on.
    fill(&s, 4);
    s.start().unwrap();
    until("it plays again", || s.position().frames > 0);
}

#[test]
fn loopback_gives_silence() {
    let _g = alone();
    let s = Stream::open(&loopback(1000)).unwrap();
    assert!(s.space(10).0.is_empty(), "nothing to fill");
    s.commit(10);
    assert_eq!(s.padding(), 0);
    s.start().unwrap();
    until("the ring fills up", || s.padding() == 1000);
    let (a, b) = s.ready();
    assert_eq!(a.len() + b.len(), 8000);
    // SAFETY: filled, and nothing else reads this stream.
    assert!(unsafe { (*a).iter().chain(&*b) }.all(|x| *x == 0));
    s.consume(900);
    until("and fills up again", || s.padding() == 1000);
    let (a, b) = s.ready();
    assert_eq!((a.len(), b.len()), (100 * 8, 900 * 8));
    // What found no room is lost, but counts as played.
    let i = s.info().unwrap();
    assert!(i.starved > 0 && i.played == 1900 + i.starved, "{} played, {} lost", i.played, i.starved);
}

#[test]
fn two_threads_one_stream() {
    let _g = alone();
    let s = Stream::open(&format(960)).unwrap();
    std::thread::scope(|t| {
        s.start().unwrap();
        let filler = t.spawn(|| {
            let (mut n, start) = (0, Instant::now());
            while start.elapsed() < Duration::from_millis(200) {
                n += u64::from(fill(&s, 4));
                std::thread::yield_now();
            }
            n
        });
        let mut last = s.position();
        while !filler.is_finished() {
            let p = s.position();
            assert!(p.frames >= last.frames && p.time >= last.time, "a position never goes back");
            assert!(s.padding() <= 960);
            last = p;
        }
        s.stop().unwrap();
        let filled = filler.join().unwrap();
        assert!(filled > 960);
        assert_eq!(filled, s.info().unwrap().played + u64::from(s.padding()), "every frame is taken once");
    });
}

#[test]
fn volumes_are_cleaned_and_checked() {
    let _g = alone();
    let s = Stream::open(&format(480)).unwrap();
    assert_eq!(s.set_volume(&[f32::NAN, 7.0]), Ok(()));
    assert_eq!(s.set_volume(&[]), Ok(()));
    assert_eq!(s.set_volume(&[1.0; 9]), Err(status::INVALID_PARAMETER));
    let units: Vec<f32> = [f32::NAN, -1.0, 0.25, 2.0, f32::INFINITY].map(unit).to_vec();
    assert_eq!(units, [0.0, 0.0, 0.25, 1.0, 1.0]);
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
fn the_control() {
    let _g = alone();
    let c = Control::open().unwrap();
    let o = c.outputs().unwrap();
    assert_eq!((o.count, o.outputs[0].kind, o.outputs[0].plugged), (1, KIND_NULL, 1));
    assert!(o.outputs[0].name.starts_with(&"No sound card\0".encode_utf16().collect::<Vec<_>>()));

    c.set_master(Level { volume: 0.5, muted: 7 }).unwrap();
    let l = c.levels(&mut []).unwrap();
    assert_eq!((l.master.volume, l.master.muted), (0.5, 1));
    c.set_master(Level { volume: f32::NAN, muted: 0 }).unwrap();
    assert_eq!(c.levels(&mut []).unwrap().master.volume, 0.0);
    c.set_master(Level { volume: 1.0, muted: 0 }).unwrap();

    assert_eq!(c.set_output(5), Err(status::INVALID_PARAMETER));
    c.set_output(o.outputs[0].id).unwrap();
    assert_eq!(c.levels(&mut []).unwrap().chosen, o.outputs[0].id);
    c.set_output(DEFAULT).unwrap();

    // A stream brings its session, which counts it while it runs.
    let id = [9; 16];
    let find = || {
        let mut all = vec![Session::zeroed(); 64];
        let n = c.levels(&mut all).unwrap().count as usize;
        *all[..n].iter().find(|s| s.id == id).unwrap()
    };
    let s = Stream::open(&StreamFormat { session: id, ..format(480) }).unwrap();
    assert_eq!((find().active, find().process), (0, std::process::id()));
    s.start().unwrap();
    assert_eq!(find().active, 1);
    drop(s);
    assert_eq!((find().active, find().level.volume), (0, 1.0));
    assert!(find().program[0] != 0);

    c.name_session(id, &[u16::from(b'x'); 100]).unwrap();
    assert_eq!((find().name[62], find().name[63]), (u16::from(b'x'), 0));
    c.set_session(id, std::process::id(), Level { volume: 0.25, muted: 1 }).unwrap();
    assert_eq!((find().level.volume, find().level.muted), (0.25, 1));
    assert_eq!(c.set_session(id, 1, Level { volume: 1.0, muted: 0 }), Err(status::NOT_FOUND));
}

#[test]
fn waits_for_a_change() {
    let _g = alone();
    let c = Control::open().unwrap();
    let serial = c.levels(&mut []).unwrap().serial;
    assert_eq!(c.wait(serial, 0), Ok(serial));
    let start = Instant::now();
    assert_eq!(c.wait(serial, 30), Ok(serial), "the time is up");
    assert!(start.elapsed() >= Duration::from_millis(25));
    assert_eq!(c.wait(serial.wrapping_sub(1), u32::MAX), Ok(serial), "changed already");
    std::thread::scope(|t| {
        let waiting = t.spawn(|| c.wait(serial, u32::MAX));
        sleep(20);
        c.set_master(Level { volume: 1.0, muted: 0 }).unwrap();
        assert_eq!(waiting.join().unwrap(), Ok(serial.wrapping_add(1)));
    });
}

#[test]
fn cancel_ends_every_wait() {
    let _g = alone();
    let (c, other) = (Control::open().unwrap(), Control::open().unwrap());
    let serial = c.levels(&mut []).unwrap().serial;
    std::thread::scope(|t| {
        let waiting = [t.spawn(|| c.wait(serial, u32::MAX)), t.spawn(|| c.wait(serial, u32::MAX))];
        sleep(20);
        c.cancel();
        for w in waiting {
            assert_eq!(w.join().unwrap(), Err(status::CANCELLED));
        }
    });
    assert_eq!(c.wait(0, 0), Err(status::CANCELLED), "later ones too");
    let serial = other.levels(&mut []).unwrap().serial;
    assert_eq!(other.wait(serial, 0), Ok(serial), "but nobody else's");
}

#[test]
fn dropping_leaves_no_handles() {
    #[link(name = "kernel32", kind = "raw-dylib")]
    unsafe extern "system" {
        fn GetProcessHandleCount(process: usize, count: *mut u32) -> i32;
    }
    let _g = alone();
    let count = || {
        let mut n = 0;
        // SAFETY: this process, our variable.
        unsafe { GetProcessHandleCount(usize::MAX, &mut n) };
        n
    };
    let once = || {
        let s = Stream::open(&format(480)).unwrap();
        let event = Handle::new_event().unwrap();
        s.set_event(event.raw()).unwrap();
        fill(&s, 4);
        s.start().unwrap();
    };
    once(); // whatever the first one makes for good
    let before = count();
    for _ in 0..50 {
        once();
    }
    // Other tests' threads come and go meanwhile.
    assert!(count() < before + 40, "{before} handles, then {}", count());
}

#[test]
fn a_position_is_what_was_mixed_less_what_is_to_come() {
    let i = StreamInfo { played: 4_800, time: 1_000_000, starved: 0, state: RUNNING, reserved: 0 };
    let at = |now| heard(&i, 48_000, now);
    assert_eq!([at(1_000_000), at(950_000), at(800_000)], [4_800, 4_560, 3_840]);
    assert_eq!([at(999_999), at(u64::MAX)], [4_799, 4_800], "never beyond it");
    assert_eq!([heard(&i, 200_000, 0), heard(&StreamInfo { time: u64::MAX, ..i }, 200_000, 0)], [0, 0], "nor below 0");
}

/// A sound shorter than a period, at a rate of its own: the ring is drained,
/// and the position comes to its end though the stream runs on.
#[test]
fn a_position_moves_smoothly_to_the_end() {
    let _g = alone();
    for (rate, frames) in [(48_000, 4_800), (11_025, 37)] {
        let s = Stream::open(&StreamFormat { rate, ..format(frames) }).unwrap();
        fill(&s, 4);
        s.start().unwrap();
        let (start, mut last, mut places) = (Instant::now(), s.position(), 0);
        while last.frames < u64::from(frames) {
            assert!(start.elapsed() < Duration::from_secs(5), "{} of {frames} frames", last.frames);
            let p = s.position();
            assert!(p.frames >= last.frames && p.time >= last.time);
            places += u32::from(p.frames > last.frames);
            last = p;
        }
        assert!(places > frames / 480 + 2, "only {places} places between 0 and {frames}");
        let i = s.info().unwrap();
        assert_eq!((i.played, i.state, s.padding()), (u64::from(frames), RUNNING, 0));
        s.stop().unwrap();
        s.reset().unwrap();
        assert_eq!(s.position().frames, 0);
    }
}

/// One thread asks for the position while another resets the stream: what
/// the first was told before counts no more.
#[test]
fn a_reset_is_not_undone() {
    let (s, fake) = Fake::stream(&format(480));
    fake.info.lock().unwrap().played = 1_000;
    assert_eq!(s.position().frames, 1_000);
    let other = s.clone();
    *fake.meanwhile.lock().unwrap() = Some(Box::new(move || other.reset().unwrap()));
    assert_eq!(s.position().frames, 0, "overtaken by the reset");
    assert_eq!(s.position().frames, 0, "and after it");
    fake.info.lock().unwrap().played = 10;
    assert_eq!(s.position().frames, 10);
    // As many resets as are told apart, and one more.
    for _ in 0..=1 << 16 {
        s.reset().unwrap();
    }
    assert_eq!(s.position().frames, 0);
    fake.info.lock().unwrap().played = 20;
    assert_eq!(s.position().frames, 20);
}

/// DLLs keep both in objects that any thread may use.
#[test]
fn both_are_any_threads() {
    fn shared<T: Send + Sync>() {}
    shared::<Stream>();
    shared::<Control>();
}
