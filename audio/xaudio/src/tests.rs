//! The engine's objects, errors and events (it is silent as yet).

use super::*;
use alloc::rc::Rc;
use alloc::vec;
use core::cell::Cell;
use Event::*;

/// 48 kHz, one channel of 16 bits.
const MONO: Format = Format { channels: 1, rate: 48_000, sample: Sample::I16 };
static BYTES: [u8; 16] = [0; 16];

/// A buffer of `frames` frames of [`MONO`] (its bytes are never read).
fn buffer(frames: u32, context: usize) -> Buffer {
    Buffer { flags: 0, bytes: BYTES.as_ptr(), len: frames * 2, play: (0, 0), looped: (0, 0), loops: 0, context }
}

/// An engine with a stereo master of 48 kHz.
fn engine() -> (Engine, Voice) {
    let mut e = Engine::new();
    let m = e.master(2, 48_000).unwrap();
    (e, m)
}

fn source(e: &mut Engine) -> Voice {
    e.source(&MONO, 0, 2.0, vec![]).unwrap()
}

/// A pass and its events, without the engine's own two.
fn pass(e: &mut Engine) -> Vec<Event> {
    let mut out = [1.0f32; 960];
    let mut events = Vec::new();
    e.run(&mut out, &mut |x| events.push(x));
    assert!(out.iter().all(|&s| s == 0.0));
    assert_eq!((events.remove(0), events.pop()), (PassStart, Some(PassEnd)));
    events
}

struct Chain(u32, u32, Rc<Cell<usize>>);

impl Effect for Chain {
    fn channels(&self) -> (u32, u32) {
        (self.0, self.1)
    }
    fn run(&mut self, _: &[f32], _: &mut [f32], _: bool) -> bool {
        false
    }
    fn parameters(&mut self, bytes: &[u8]) {
        self.2.set(bytes.len());
    }
}

#[test]
fn voices_need_a_master_and_their_outputs() {
    let mut e = Engine::new();
    assert_eq!(e.source(&MONO, 0, 2.0, vec![]), Err(Error::Master));
    assert_eq!(e.submix(2, 48_000, 0, vec![]), Err(Error::Master));
    assert_eq!(e.master(0, 48_000), Err(Error::Invalid));
    let m = e.master(2, 48_000).unwrap();
    assert_eq!(e.master(2, 48_000), Err(Error::Master));
    let (s, a, b) = (source(&mut e), e.submix(2, 48_000, 1, vec![]).unwrap(), e.submix(2, 44_100, 2, vec![]).unwrap());
    let to = |v| Route { to: v, filter: false };
    assert_eq!(e.destroy(m), Err(Error::InUse));
    assert_eq!(e.set(s, Set::Outputs(&[to(a), to(m)]), 0), Ok(()));
    assert_eq!(e.set(s, Set::Outputs(&[to(a), to(b)]), 0), Err(Error::Invalid)); // two rates
    assert_eq!(e.set(a, Set::Outputs(&[to(b)]), 0), Ok(()));
    assert_eq!(e.set(b, Set::Outputs(&[to(a)]), 0), Err(Error::Invalid)); // an earlier stage
    assert_eq!(e.set(a, Set::Outputs(&[to(s)]), 0), Err(Error::Invalid));
    assert_eq!(e.set(m, Set::Outputs(&[to(a)]), 0), Err(Error::WrongVoice));
    assert_eq!(e.destroy(a), Err(Error::InUse));
    assert_eq!(e.destroy(s), Ok(()));
    assert_eq!(e.destroy(s), Err(Error::NoVoice));
    assert_eq!((e.destroy(a), e.destroy(b), e.destroy(m)), (Ok(()), Ok(()), Ok(())));
    assert_ne!(e.master(2, 48_000).unwrap(), m);
}

#[test]
fn setters_check() {
    let (mut e, m) = engine();
    let got = Rc::new(Cell::new(0));
    let s = e.source(&MONO, USE_FILTER, 2.0, vec![Box::new(Chain(1, 2, got.clone()))]).unwrap();
    assert_eq!(e.source(&MONO, 0, 2.0, vec![Box::new(Chain(2, 2, got.clone()))]), Err(Error::Invalid));
    let matrix = |to, from, gains| Set::Matrix { to, from, into: 2, gains };
    assert_eq!(e.set(s, matrix(None, 2, &[1.0; 4]), 0), Ok(()));
    assert_eq!(e.set(s, matrix(Some(m), 1, &[1.0; 2]), 0), Err(Error::Invalid));
    assert_eq!(e.set(s, matrix(Some(s), 2, &[1.0; 4]), 0), Err(Error::Invalid));
    assert_eq!(e.set(s, Set::Channels(&[1.0; 2]), 0), Err(Error::Invalid));
    assert_eq!(e.set(m, Set::Channels(&[1.0; 2]), 0), Ok(()));
    assert_eq!(e.set(m, Set::Start, 0), Err(Error::WrongVoice));
    let f = Filter { kind: 0, frequency: 0.5, one_over_q: 1.0 };
    assert_eq!(e.set(s, Set::Filter(f), 0), Ok(()));
    assert_eq!(e.set(s, Set::OutputFilter(m, f), 0), Err(Error::WrongVoice));
    assert_eq!(e.set(s, Set::Effect { index: 1, on: true }, 0), Err(Error::Invalid));
    assert_eq!(e.set(s, Set::Parameters { index: 0, bytes: &[0; 5] }, 0), Ok(()));
    assert_eq!(got.get(), 5);
    assert_eq!(e.submit(m, buffer(1, 0)), Err(Error::WrongVoice));
    assert_eq!(e.state(m), None);
}

#[test]
fn buffers_play_in_order() {
    let (mut e, _) = engine();
    let s = source(&mut e);
    e.submit(s, buffer(700, 1)).unwrap();
    e.submit(s, Buffer { flags: END_OF_STREAM, ..buffer(200, 2) }).unwrap();
    assert_eq!(pass(&mut e), []); // not started
    assert_eq!(e.state(s), Some((0, 2, 0)));
    e.set(s, Set::Start, 0).unwrap();
    assert_eq!(pass(&mut e), [VoicePassStart(s, 0), BufferStart(s, 1), VoicePassEnd(s)]);
    assert_eq!(e.state(s), Some((1, 2, 480)));
    assert_eq!(pass(&mut e), [VoicePassStart(s, 120), BufferEnd(s, 1), BufferStart(s, 2), BufferEnd(s, 2), StreamEnd(s), VoicePassEnd(s)]);
    assert_eq!(e.state(s), Some((0, 0, 0)));
    assert_eq!(pass(&mut e), [VoicePassStart(s, 960), VoicePassEnd(s)]);
}

#[test]
fn ratio_and_rate() {
    let (mut e, _) = engine();
    let s = e.source(&Format { rate: 22_050, ..MONO }, 0, 2.0, vec![]).unwrap();
    e.submit(s, buffer(100_000, 1)).unwrap();
    e.set(s, Set::Start, 0).unwrap();
    for _ in 0..100 {
        pass(&mut e);
    }
    assert_eq!(e.state(s).unwrap().2, 22_050);
    e.set(s, Set::Ratio(5.0), 0).unwrap(); // held at 2
    for _ in 0..100 {
        pass(&mut e);
    }
    assert_eq!(e.state(s).unwrap().2, 3 * 22_050);
    let fixed = e.source(&MONO, NO_PITCH, 2.0, vec![]).unwrap();
    assert_eq!(e.set(fixed, Set::Ratio(1.5), 0), Err(Error::WrongVoice));
}

#[test]
fn loops() {
    let (mut e, _) = engine();
    let s = source(&mut e);
    // 100 frames, then 200 to 300 twice more, then to 350: 540 in all.
    e.submit(s, Buffer { play: (200, 150), looped: (200, 100), loops: 2, ..buffer(400, 7) }).unwrap();
    e.set(s, Set::Start, 0).unwrap();
    assert_eq!(pass(&mut e), [VoicePassStart(s, 260), BufferStart(s, 7), LoopEnd(s, 7), LoopEnd(s, 7), BufferEnd(s, 7), VoicePassEnd(s)]);
    assert_eq!(e.state(s).unwrap().2, 350);
    e.submit(s, Buffer { loops: LOOP_FOREVER, ..buffer(480, 8) }).unwrap();
    assert_eq!(pass(&mut e), [VoicePassStart(s, 0), BufferStart(s, 8), LoopEnd(s, 8), VoicePassEnd(s)]);
    assert_eq!(pass(&mut e), [VoicePassStart(s, 0), LoopEnd(s, 8), VoicePassEnd(s)]);
    e.set(s, Set::ExitLoop, 0).unwrap();
    assert_eq!(pass(&mut e), [VoicePassStart(s, 0), BufferEnd(s, 8), VoicePassEnd(s)]);
}

#[test]
fn bad_buffers() {
    let (mut e, _) = engine();
    let s = source(&mut e);
    for bad in [
        buffer(0, 0),
        Buffer { bytes: core::ptr::null(), ..buffer(8, 0) },
        Buffer { len: 3, ..buffer(8, 0) },
        Buffer { play: (4, 5), ..buffer(8, 0) },
        Buffer { play: (u32::MAX, u32::MAX), ..buffer(8, 0) },
        Buffer { looped: (0, 4), ..buffer(8, 0) },
        Buffer { play: (4, 4), looped: (0, 4), loops: 1, ..buffer(8, 0) },
        Buffer { loops: 256, ..buffer(8, 0) },
    ] {
        assert_eq!(e.submit(s, bad), Err(Error::Invalid));
    }
    for i in 0..MAX_BUFFERS {
        e.submit(s, buffer(8, i)).unwrap();
    }
    assert_eq!(e.submit(s, buffer(8, 0)), Err(Error::Full));
}

#[test]
fn flush_keeps_what_plays() {
    let (mut e, _) = engine();
    let s = source(&mut e);
    for i in 1..=3 {
        e.submit(s, buffer(1000, i)).unwrap();
    }
    e.set(s, Set::Start, 0).unwrap();
    pass(&mut e);
    e.flush(s).unwrap();
    assert_eq!(e.state(s), Some((1, 1, 480)));
    assert_eq!(pass(&mut e), [BufferEnd(s, 2), BufferEnd(s, 3), VoicePassStart(s, 0), VoicePassEnd(s)]);
    e.end_of_stream(s).unwrap();
    assert_eq!(pass(&mut e)[1..3], [BufferEnd(s, 1), StreamEnd(s)]);
    e.submit(s, buffer(1000, 4)).unwrap();
    pass(&mut e);
    e.set(s, Set::Stop { tails: false }, 0).unwrap();
    e.flush(s).unwrap();
    assert_eq!(pass(&mut e), [BufferEnd(s, 4)]);
}

#[test]
fn operation_sets_wait() {
    let (mut e, m) = engine();
    let (a, b, gone) = (source(&mut e), source(&mut e), source(&mut e));
    e.set(a, Set::Start, 1).unwrap();
    e.set(b, Set::Start, 2).unwrap();
    e.set(gone, Set::Start, 1).unwrap();
    assert_eq!(e.set(m, Set::Start, 1), Err(Error::WrongVoice)); // said at once
    e.destroy(gone).unwrap();
    assert_eq!(pass(&mut e), []);
    e.commit(1);
    assert_eq!(pass(&mut e), [VoicePassStart(a, 960), VoicePassEnd(a)]);
    e.set(a, Set::Stop { tails: false }, 3).unwrap();
    e.commit(0); // all of them
    assert_eq!(pass(&mut e), [VoicePassStart(b, 960), VoicePassEnd(b)]);
}
