//! A program that plays: a stream, its ring and its event.

use crate::nt::{self, Device, Event, LONG_MS, SUCCESS, View, check, close, frame, gives};
use core::sync::atomic::Ordering;
use opos_winabi::audio as abi;
use opos_winabi::plain::Plain;

/// Frames of the players' rings: 100 ms.
pub const RING: u32 = 4_800;

pub fn format(ring: u32, session: [u8; 16]) -> abi::StreamFormat {
    abi::StreamFormat { rate: abi::RATE, channels: 2, mask: 0, sample: abi::SAMPLE_I16, ring, flags: 0, session }
}

pub struct Player {
    pub device: Device,
    pub view: View,
    pub event: Event,
    ring: u32,
}

impl Player {
    /// A stream that is ready to start.
    pub fn new(ring: u32, session: [u8; 16]) -> Player {
        let device = Device::open(abi::STREAM);
        let opened: abi::StreamOpened = device.get(abi::FORMAT, format(ring, session).as_bytes());
        check(opened.frame == 4 && opened.bytes as usize >= abi::RING_DATA + ring as usize * 4, format_args!("a ring of {} bytes", opened.bytes));
        let view = View::new(opened.section);
        close(opened.section);
        let event = Event::new();
        gives(device.tell(abi::EVENT, &event.0), SUCCESS, format_args!("EVENT"));
        Player { device, view, event, ring }
    }

    /// Writes numbered frames up to frame `end`, as many as fit.
    pub fn fill(&self, end: u64) -> u64 {
        let r = self.view.ring();
        let from = r.written.load(Ordering::Relaxed);
        let to = end.min(r.read.load(Ordering::Acquire) + u64::from(self.ring));
        for n in from..to {
            // SAFETY: a frame of the ring that the mixer has read.
            unsafe { self.view.frame(n, self.ring).write_volatile(frame(n)) };
        }
        r.written.store(to.max(from), Ordering::Release);
        to.max(from)
    }

    pub fn info(&self) -> abi::StreamInfo {
        self.device.get(abi::INFO, &[])
    }

    pub fn start(&self) {
        gives(self.device.bare(abi::START), SUCCESS, format_args!("START"));
    }

    /// Fills the ring until it holds everything up to `end` and `done`.
    fn go_on(&self, end: u64, mut done: impl FnMut(&abi::StreamInfo) -> bool) {
        let mut last = 0;
        loop {
            let written = self.fill(end);
            let i = self.info();
            check(i.played >= last && i.played <= written, format_args!("{} frames played after {last}, of {written}", i.played));
            last = i.played;
            if done(&i) {
                return;
            }
            if !check(i.state == abi::RUNNING, format_args!("state {} while playing", i.state)) || !check(self.event.wait(LONG_MS), format_args!("no event at frame {last} of {end}")) {
                return;
            }
        }
    }

    /// STOP: afterwards the ring is the program's own.
    fn stop(&self) {
        let t = nt::now();
        gives(self.device.bare(abi::STOP), SUCCESS, format_args!("STOP"));
        // One that gave up waiting for the mixer promises nothing.
        let settled = nt::ms_since(t) < 95;
        let r = self.view.ring();
        let read = r.read.load(Ordering::Acquire);
        nt::sleep(60);
        let after = r.read.load(Ordering::Acquire);
        check(after == read || !settled, format_args!("the mixer read on after STOP: {read}, {after}"));
        check(self.info().state == abi::STOPPED, format_args!("not stopped"));
    }

    fn reset(&self) {
        gives(self.device.bare(abi::RESET), SUCCESS, format_args!("RESET"));
        let r = self.view.ring();
        r.written.store(0, Ordering::Release);
        r.read.store(0, Ordering::Release);
        let i = self.info();
        check((i.played, i.starved, i.time) == (0, 0, 0), format_args!("RESET left {} played, {} starved", i.played, i.starved));
    }
}

/// Plays `total` frames with a pause in the middle, then a little more
/// after a RESET.
pub fn play(total: u64) {
    let p = Player::new(RING, [0; 16]);
    p.fill(total);
    p.start();
    p.go_on(total, |i| i.played >= total / 2);
    p.stop();
    p.start();
    p.go_on(total, |i| i.played == total);
    p.stop();
    p.reset();
    p.fill(960);
    p.start();
    p.go_on(960, |i| i.played == 960);
    p.stop();
}

extern "system" fn churn(device: usize) -> u32 {
    let device = Device(device as u64);
    loop {
        device.bare(abi::START);
        device.bare(abi::STOP);
    }
}

/// Plays as far as step `n`, says so, and waits to be killed there.
pub fn step(n: u64) {
    let here = |at: u64| {
        if n == at {
            Event::named(nt::STEP).set();
            nt::sleep(nt::FOREVER);
        }
    };
    let device = Device::open(abi::STREAM);
    here(1);
    let opened: abi::StreamOpened = device.get(abi::FORMAT, format(RING, [0; 16]).as_bytes());
    here(2);
    let view = View::new(opened.section);
    here(3);
    let event = Event::new();
    gives(device.tell(abi::EVENT, &event.0), SUCCESS, format_args!("EVENT"));
    let p = Player { device, view, event, ring: RING };
    here(4);
    p.fill(u64::MAX / 2);
    here(5);
    p.start();
    here(6);
    p.go_on(u64::MAX / 2, |i| i.played > 2_400);
    here(7);
    p.stop();
    p.reset();
    here(8);
    // Killed at any point of STARTs and STOPs.
    let _thread = nt::thread(churn, p.device.0 as usize);
    nt::sleep(50);
    here(9);
    check(false, format_args!("no step {n}"));
}
