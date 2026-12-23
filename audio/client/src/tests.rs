//! The library on the host. Windows has no `\Device\Audio`, so these run on
//! the stand-in; the device's side is tested in OpOS.

use super::*;
use crate::nt::Handle;
use opos_winabi::audio::{DEFAULT, KIND_NULL, RUNNING, SAMPLE_F32, SAMPLE_I16, SAMPLE_I24, STOPPED};
use opos_winabi::plain::Plain;
use std::sync::{Mutex, MutexGuard, PoisonError};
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

/// Waits until `done`, for at most five seconds.
fn until(what: &str, mut done: impl FnMut() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(5), "{what}");
        sleep(2);
    }
}

/// Fills all the room there is; how many frames that was.
fn fill(s: &mut Stream, frame: usize) -> u32 {
    let (a, b) = s.space(u32::MAX);
    a.fill(0);
    b.fill(0);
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
    let mut s = Stream::open(&format(1000)).unwrap();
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
        let mut s = Stream::open(&StreamFormat { rate, ..format(rate) }).unwrap();
        fill(&mut s, 4);
        let from = nt::now();
        s.start().unwrap();
        sleep(300);
        s.stop().unwrap();
        let most = (nt::now() - from) * u64::from(rate) / 10_000_000;
        let p = s.position();
        assert!(p.frames <= most && p.frames > most / 3, "{} of {most} frames", p.frames);
        assert_eq!(u64::from(rate - s.padding()), p.frames);
        // Exactly the periods that were over at the position's time.
        let i = s.info().unwrap();
        assert_eq!((i.state, i.starved, i.time), (STOPPED, 0, p.time));
        assert!(p.time > from && p.time <= nt::now());
    }
}

#[test]
fn an_empty_ring_starves_and_sets_its_event() {
    let _g = alone();
    let mut s = Stream::open(&format(100)).unwrap();
    fill(&mut s, 4);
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
    let mut s = Stream::open(&format(48_000)).unwrap();
    fill(&mut s, 4);
    s.start().unwrap();
    s.start().unwrap();
    assert_eq!(s.reset(), Err(status::INVALID_DEVICE_STATE));
    until("something is played", || s.position().frames > 0);
    s.stop().unwrap();
    s.stop().unwrap();
    let (padding, position) = (s.padding(), s.position());
    sleep(40);
    assert_eq!((s.padding(), s.position()), (padding, position), "a stopped stream stands still");
    s.reset().unwrap();
    assert_eq!((s.padding(), s.position().frames), (0, 0));
    assert_eq!(s.space(u32::MAX).0.len(), 48_000 * 4, "in one part again");
    // And it plays on.
    fill(&mut s, 4);
    s.start().unwrap();
    until("it plays again", || s.position().frames > 0);
}

#[test]
fn loopback_gives_silence() {
    let _g = alone();
    let mut s = Stream::open(&loopback(1000)).unwrap();
    assert!(s.space(10).0.is_empty(), "nothing to fill");
    s.commit(10);
    assert_eq!(s.padding(), 0);
    s.start().unwrap();
    until("the ring fills up", || s.padding() == 1000);
    let (a, b) = s.ready();
    assert_eq!(a.len() + b.len(), 8000);
    assert!(a.iter().chain(b).all(|x| *x == 0));
    s.consume(900);
    until("and fills up again", || s.padding() == 1000);
    let (a, b) = s.ready();
    assert_eq!((a.len(), b.len()), (100 * 8, 900 * 8));
}

#[test]
fn two_threads_one_stream() {
    let _g = alone();
    /// As a DLL shares a stream between the thread that fills it and the
    /// others.
    struct Two(core::cell::UnsafeCell<Stream>);
    // SAFETY: one thread fills, the other asks (`Stream`'s own rule).
    unsafe impl Sync for Two {}
    let two = Two(Stream::open(&format(960)).unwrap().into());
    let two = &two;
    let mut filled = 0;
    std::thread::scope(|t| {
        // SAFETY: only `&self` calls on this thread.
        let asks = unsafe { &*two.0.get() };
        asks.start().unwrap();
        let filler = t.spawn(|| {
            // SAFETY: the only thread that fills.
            let s = unsafe { &mut *two.0.get() };
            let (mut n, start) = (0, Instant::now());
            while start.elapsed() < Duration::from_millis(200) {
                n += u64::from(fill(s, 4));
                std::thread::yield_now();
            }
            n
        });
        let mut last = asks.position();
        while !filler.is_finished() {
            let p = asks.position();
            assert!(p.frames >= last.frames && p.time >= last.time, "a position never goes back");
            assert!(asks.padding() <= 960);
            last = p;
        }
        asks.stop().unwrap();
        filled = filler.join().unwrap();
        assert_eq!(filled, asks.position().frames + u64::from(asks.padding()), "every frame is taken once");
    });
    assert!(filled > 960);
}

#[test]
fn volumes_are_cleaned_and_checked() {
    let _g = alone();
    let s = Stream::open(&format(480)).unwrap();
    assert_eq!(s.set_volume(&[f32::NAN, 7.0]), Ok(()));
    assert_eq!(s.set_volume(&[]), Ok(()));
    assert_eq!(s.set_volume(&[1.0; 9]), Err(status::INVALID_PARAMETER));
    let factors: Vec<f32> = [f32::NAN, -1.0, 0.25, 2.0, f32::INFINITY].map(factor).to_vec();
    assert_eq!(factors, [0.0, 0.0, 0.25, 1.0, 1.0]);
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
        let mut s = Stream::open(&format(480)).unwrap();
        let event = Handle::new_event().unwrap();
        s.set_event(event.raw()).unwrap();
        fill(&mut s, 4);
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
