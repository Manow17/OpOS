//! The mixer, in audiodg.exe's place: it takes every stream's frames at the
//! card's pace, checks that they are the ones that follow, and says so.
//! `slow` puts pauses where a STOP must not get past it: within a pass, and
//! between a new list of streams and its first use.

use crate::nt::{self, Device, Event, SUCCESS, View, check, close, frame, gives};
use alloc::vec::Vec;
use core::sync::atomic::Ordering;
use opos_winabi::audio as abi;
use opos_winabi::plain::Plain;

/// Peaks every running stream is said to have, and the mix.
pub const PEAK: [f32; 2] = [0.25, 0.5];

/// A stream; its section's handle is the mixer's to close, once the stream
/// has gone.
struct Track {
    now: abi::MixStream,
    view: View,
    starved: u64,
}

impl Drop for Track {
    fn drop(&mut self) {
        close(self.now.section);
    }
}

struct Mixer {
    device: Device,
    /// Of the list in use.
    serial: u32,
    tracks: Vec<Track>,
    slow: bool,
}

impl Mixer {
    /// Fetches the streams, maps the new ones and forgets the ended ones.
    fn update(&mut self) {
        let (head, list) = self.device.list::<abi::Streams, abi::MixStream>(abi::STREAMS, abi::MAX_STREAMS);
        check(list.len() == head.count as usize, format_args!("{} of {} streams", list.len(), head.count));
        if self.slow {
            nt::sleep(15);
        }
        self.tracks.retain(|t| list.iter().any(|s| s.id == t.now.id));
        for s in list {
            match self.tracks.iter_mut().find(|t| t.now.id == s.id) {
                Some(t) => {
                    check(t.now.section == s.section, format_args!("stream {} has another handle", s.id));
                    if t.now.epoch != s.epoch {
                        t.starved = 0;
                    }
                    t.now = s;
                }
                None => {
                    let view = View::new(s.section);
                    self.tracks.push(Track { now: s, view, starved: s.starved });
                }
            }
        }
        self.serial = head.serial;
    }

    /// Takes up to `frames` frames of every running stream.
    fn pass(&mut self, frames: u64, time: u64) {
        let (mut done, mut taken) = (Vec::new(), Vec::new());
        for t in self.tracks.iter_mut().filter(|t| t.now.state == abi::RUNNING) {
            let r = t.view.ring();
            let read = r.read.load(Ordering::Relaxed);
            let there = r.written.load(Ordering::Acquire).wrapping_sub(read);
            let n = if there > u64::from(t.now.format.ring) { 0 } else { there.min(frames) };
            for i in read..read + n {
                // SAFETY: a frame of the ring that the program has written.
                let f = unsafe { t.view.frame(i, t.now.format.ring).read_volatile() };
                check(f == frame(i), format_args!("stream {}: frame {i} is {f:?}", t.now.id));
            }
            t.starved += frames - n;
            done.extend_from_slice(abi::StreamDone { played: read + n, starved: t.starved, id: t.now.id, epoch: t.now.epoch, peak: PEAK }.as_bytes());
            taken.push((r, read + n));
        }
        if self.slow {
            nt::sleep(20);
        }
        for (r, read) in &taken {
            r.read.store(*read, Ordering::Release);
        }
        let head = abi::Mixed { time, peak: PEAK, late_host: 0, late_own: 0, count: taken.len() as u32, serial: self.serial };
        let mut data = Vec::from(head.as_bytes());
        data.extend_from_slice(&done);
        let _: u32 = self.device.get(abi::DONE, &data);
    }
}

pub fn run(slow: bool) {
    let quit = Event::named(nt::QUIT);
    let mut m = Mixer { device: Device::open(abi::MIXER), serial: 0, tracks: Vec::new(), slow };
    let render = Device::open(abi::RENDER);
    let head: abi::Streams = m.device.list::<_, abi::MixStream>(abi::STREAMS, 0).0;
    let how = abi::OpenOutput { output: head.output, rate: abi::RATE, bits: abi::BITS_16, period: abi::PERIOD, periods: abi::PERIODS, reserved: 0 };
    let opened: abi::OpenedOutput = render.get(abi::OPEN, how.as_bytes());
    let card = View::new(opened.section);
    close(opened.section);
    check(card.bytes >= opened.bytes as usize && opened.bytes == abi::PERIOD * abi::PERIODS * opened.frame, format_args!("a buffer of {} bytes", opened.bytes));
    m.update();
    gives(render.bare(abi::START), SUCCESS, format_args!("START of the card"));
    let mut periods = 0;
    while !quit.wait(0) {
        let now: abi::OutputNow = render.get(abi::WAIT, abi::WaitOutput { periods, serial: m.serial, timeout: 1_000 }.as_bytes());
        if !check(now.periods > periods || now.serial != m.serial, format_args!("no period within a second after {periods}")) {
            break;
        }
        check(u64::from(now.late) <= now.periods, format_args!("{} of {} periods late", now.late, now.periods));
        if now.serial != m.serial {
            m.update();
            // Said at once: a STOP waits for it.
            m.pass(0, now.time);
        }
        if now.periods > periods {
            let frames = (now.periods - periods).min(u64::from(abi::PERIODS)) * u64::from(abi::PERIOD);
            periods = now.periods;
            m.pass(frames, now.time);
        }
    }
    gives(render.bare(abi::STOP), SUCCESS, format_args!("STOP of the card"));
}
