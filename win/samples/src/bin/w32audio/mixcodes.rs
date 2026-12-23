//! Every control code of the mixer's devices, MIXER and RENDER. No mixer
//! was started, so this program may be it.

use crate::codes::{cancel, foreign, lengths, waiting};
use crate::nt::{self, *};
use crate::player::{Player, RING};
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU64, Ordering};
use opos_winabi::audio as abi;
use opos_winabi::plain::Plain;

pub fn run() {
    let m = Device::open(abi::MIXER);
    check(matches!(Device::try_open(abi::MIXER), Err(SHARING_VIOLATION)), format_args!("two mixers"));
    lists(&m);
    let p = passes(&m);
    drop(m);
    let m = Device::open(abi::MIXER);
    replaced(&m, p);
    settling(&m);
    drop(m);
    render();
}

fn list(m: &Device) -> (abi::Streams, Vec<abi::MixStream>) {
    m.list(abi::STREAMS, abi::MAX_STREAMS)
}

/// DONE with one stream's record.
fn done(m: &Device, serial: u32, record: abi::StreamDone) -> Result<u32, i32> {
    let mixed = abi::Mixed { time: now(), peak: [0.0; 2], late_host: 0, late_own: 0, count: 1, serial };
    m.ask(abi::DONE, &[mixed.as_bytes(), record.as_bytes()].concat())
}

fn record(s: &abi::MixStream, played: u64) -> abi::StreamDone {
    abi::StreamDone { played, starved: 0, id: s.id, epoch: s.epoch, peak: [0.0; 2] }
}

fn lists(m: &Device) {
    foreign(m, &[abi::OUTPUTS, abi::START, abi::CANCEL, abi::FORMAT, abi::LEVELS]);
    let mut short = [0u8; size_of::<abi::Streams>()];
    let n = short.len();
    gives(m.bytes(abi::STREAMS, &[], &mut short[..n - 1]).0, INFO_LENGTH_MISMATCH, format_args!("STREAMS, short"));
    gives(m.bytes(abi::STREAMS, &[0], &mut short).0, INFO_LENGTH_MISMATCH, format_args!("STREAMS with input"));
    check(list(m).0.count == 0, format_args!("streams before any"));
    let unmade = Device::open(abi::STREAM);
    let (a, b) = (Player::new(RING, [0; 16]), Player::new(960, [1; 16]));
    b.start();
    // No room, room for one, room for all.
    for room in 0..3 {
        let (head, some) = m.list::<abi::Streams, abi::MixStream>(abi::STREAMS, room);
        check(head.count == 2 && some.len() == room, format_args!("{} of {} streams in room for {room}", some.len(), head.count));
    }
    let (first, again) = (list(m).1, list(m).1);
    check(first.len() == 2 && first[0].id < first[1].id, format_args!("the streams' ids"));
    check(first[0].format.ring == RING && first[1].format.ring == 960 && first[0].state == abi::STOPPED && first[1].state == abi::RUNNING, format_args!("the streams"));
    for (s, t) in first.iter().zip(&again) {
        check(s.section != 0 && s.section == t.section, format_args!("a ring's handles {:#x}, {:#x}", s.section, t.section));
        drop(View::new(s.section));
    }
    // The mixer's view is the program's ring.
    a.fill(100);
    drop((unmade, b));
    check(list(m).1.iter().map(|s| s.id).eq([first[0].id]), format_args!("a stream that ended is listed"));
    // The handle stays the mixer's, and the ring there, until it lets go.
    drop(View::new(first[1].section));
    for s in &first {
        close(s.section);
    }
}

/// Leaves a stream of which 10 frames were played, and 7 missing.
fn passes(m: &Device) -> Player {
    let p = Player::new(RING, [0; 16]);
    p.start();
    let (head, streams) = list(m);
    let s = streams[0];
    let view = View::new(s.section);
    close(s.section);
    p.fill(100);
    check(view.ring().written.load(Ordering::Acquire) == 100, format_args!("another ring"));
    // Lengths and values.
    let mixed = abi::Mixed { time: 1, peak: [0.0; 2], late_host: 0, late_own: 0, count: 0, serial: head.serial };
    let d = record(&s, 10);
    let one = abi::Mixed { count: 1, ..mixed };
    for data in [&mixed.as_bytes()[1..], one.as_bytes(), &[mixed.as_bytes(), d.as_bytes()].concat(), &[one.as_bytes(), &d.as_bytes()[1..]].concat(), &[]] {
        check(m.ask::<u32>(abi::DONE, data).err() == Some(INFO_LENGTH_MISMATCH), format_args!("DONE of {} bytes", data.len()));
    }
    gives(m.bytes(abi::DONE, mixed.as_bytes(), &mut []).0, INFO_LENGTH_MISMATCH, format_args!("DONE without an answer"));
    for wrong in [abi::Mixed { count: 257, ..mixed }, abi::Mixed { count: u32::MAX, ..mixed }, abi::Mixed { serial: head.serial.wrapping_add(1_000), ..mixed }] {
        check(m.ask::<u32>(abi::DONE, wrong.as_bytes()).err() == Some(INVALID_PARAMETER), format_args!("DONE of {} at serial {}", wrong.count, wrong.serial));
    }
    check(!p.event.wait(0), format_args!("a refused DONE ended a period"));
    check(m.ask(abi::DONE, mixed.as_bytes()) == Ok(head.serial), format_args!("DONE's serial"));
    check(p.event.wait(LONG_MS), format_args!("the end of a period"));
    // Positions grow; other ids and epochs are passed over.
    let played = |want: u64, what: &str| check(p.info().played == want, format_args!("{what}: {} played", p.info().played));
    let _ = done(m, head.serial, abi::StreamDone { starved: 7, ..d });
    played(10, "DONE");
    // When the last frame is heard, not when the last pass was.
    let heard = p.info().time;
    nt::sleep(2);
    let _ = done(m, head.serial, d);
    check(p.info().time == heard && heard > 1, format_args!("a pass without frames moved the time from {heard} to {}", p.info().time));
    let _ = done(m, head.serial, record(&s, 5));
    played(10, "back");
    let _ = done(m, head.serial, abi::StreamDone { epoch: s.epoch + 1, ..record(&s, 50) });
    played(10, "another epoch");
    let _ = done(m, head.serial, abi::StreamDone { id: s.id + 1, ..record(&s, 50) });
    played(10, "another stream");
    // While something plays, the kernel would start a mixer of its own.
    gives(p.device.bare(abi::STOP), SUCCESS, format_args!("STOP"));
    p
}

/// A new mixer goes on where the last one was.
fn replaced(m: &Device, p: Player) {
    let streams = list(m).1;
    check(streams.len() == 1 && (streams[0].played, streams[0].starved) == (10, 7) && streams[0].section != 0, format_args!("a new mixer's list"));
    let view = View::new(streams[0].section);
    check(view.ring().written.load(Ordering::Acquire) == 100, format_args!("a new mixer's ring"));
    drop((view, p));
    close(streams[0].section);
}

/// How long the thread's STOP took, in ms and 1 more; 0 while it runs.
static STOPPED_AFTER: AtomicU64 = AtomicU64::new(0);

extern "system" fn stop(device: usize) -> u32 {
    let d = core::mem::ManuallyDrop::new(Device(device as u64));
    let t = now();
    let s = d.bare(abi::STOP);
    STOPPED_AFTER.store(ms_since(t) + 1, Ordering::Release);
    s as u32
}

/// STOP against a pass in progress: it returns after a pass that knew of
/// it, not after one that did not, and in time without any.
fn settling(m: &Device) {
    let p = Player::new(RING, [0; 16]);
    for _ in 0..5 {
        p.start();
        let (head, streams) = list(m);
        let t = now();
        STOPPED_AFTER.store(0, Ordering::Release);
        let thread = nt::thread(stop, p.device.0 as usize);
        while p.info().state == abi::RUNNING {
            nt::sleep(0);
        }
        let _ = done(m, head.serial, record(&streams[0], 0));
        nt::sleep(10);
        let early = STOPPED_AFTER.load(Ordering::Acquire) != 0;
        check(!early || ms_since(t) >= 100, format_args!("STOP returned after a pass that did not know of it"));
        let _ = done(m, list(m).0.serial, record(&streams[0], 0));
        check(thread.wait(LONG_MS), format_args!("STOP does not return"));
    }
    // Nobody mixes: STOP waits, but not for ever; the RESET after it too.
    p.start();
    for code in [abi::STOP, abi::RESET] {
        let t = now();
        gives(p.device.bare(code), SUCCESS, format_args!("code {code:#x} without a pass"));
        check((99..10_000).contains(&ms_since(t)), format_args!("code {code:#x} took {} ms", ms_since(t)));
    }
    // A pass that knew: nothing to wait for.
    let (head, streams) = list(m);
    check(streams[0].epoch == 1 && streams[0].state == abi::STOPPED, format_args!("epoch {} after one RESET", streams[0].epoch));
    let _ = done(m, head.serial, record(&streams[0], 0));
    gives(p.device.bare(abi::RESET), SUCCESS, format_args!("RESET"));
}

fn render() {
    let r = Device::open(abi::RENDER);
    foreign(&r, &[abi::FORMAT, abi::LEVELS, abi::STREAMS, abi::DONE]);
    lengths(&r, abi::OUTPUTS, 0, size_of::<abi::Outputs>());
    lengths(&r, abi::OPEN, 24, 16);
    lengths(&r, abi::START, 0, 0);
    lengths(&r, abi::STOP, 0, 0);
    lengths(&r, abi::WAIT, 16, 40);
    lengths(&r, abi::AMPLIFIER, 4, 4);
    let poll = abi::WaitOutput { periods: 0, serial: 0, timeout: 0 };
    for code in [abi::START, abi::STOP] {
        gives(r.bare(code), INVALID_DEVICE_STATE, format_args!("code {code:#x} before OPEN"));
    }
    check(r.ask::<abi::OutputNow>(abi::WAIT, poll.as_bytes()).err() == Some(INVALID_DEVICE_STATE), format_args!("WAIT before OPEN"));
    check(r.ask::<i32>(abi::AMPLIFIER, 0i32.as_bytes()).err() == Some(INVALID_DEVICE_STATE), format_args!("AMPLIFIER before OPEN"));

    let all: abi::Outputs = r.get(abi::OUTPUTS, &[]);
    let null = all.outputs[..all.count as usize].iter().find(|o| o.kind == abi::KIND_NULL).map_or(0, |o| o.id);
    let ok = abi::OpenOutput { output: null, rate: 48_000, bits: abi::BITS_16, period: 480, periods: 4, reserved: 0 };
    let wrong = [
        abi::OpenOutput { output: 0x7777, ..ok },
        abi::OpenOutput { rate: 48_001, ..ok },
        abi::OpenOutput { bits: 0, ..ok },
        abi::OpenOutput { bits: abi::BITS_16 | abi::BITS_24, ..ok },
        abi::OpenOutput { bits: 8, ..ok },
        abi::OpenOutput { period: 0, ..ok },
        abi::OpenOutput { period: 481, ..ok },
        abi::OpenOutput { period: u32::MAX & !31, ..ok },
        abi::OpenOutput { period: 1 << 17, ..ok },
        abi::OpenOutput { periods: 1, ..ok },
        abi::OpenOutput { periods: 17, ..ok },
        abi::OpenOutput { reserved: 1, ..ok },
    ];
    for (n, how) in wrong.iter().enumerate() {
        check(r.ask::<abi::OpenedOutput>(abi::OPEN, how.as_bytes()).err() == Some(INVALID_PARAMETER), format_args!("wrong OPEN {n}"));
    }
    drop(r);
    // Every rate and size of sample there is, and the largest buffer.
    for rate in abi::RATES {
        for (bits, frame) in [(abi::BITS_16, 4), (abi::BITS_24, 8), (abi::BITS_32, 8)] {
            let r = Device::open(abi::RENDER);
            let o: abi::OpenedOutput = r.get(abi::OPEN, abi::OpenOutput { rate, bits, ..ok }.as_bytes());
            check(o.frame == frame && o.bytes == 480 * 4 * frame, format_args!("{} bytes at {rate} Hz", o.bytes));
            close(o.section);
        }
    }
    let r = Device::open(abi::RENDER);
    let o: abi::OpenedOutput = r.get(abi::OPEN, abi::OpenOutput { period: 1 << 14, periods: 16, ..ok }.as_bytes());
    check(o.bytes == 1 << 20, format_args!("the largest buffer: {} bytes", o.bytes));
    close(o.section);
    drop(r);

    let r = Device::open(abi::RENDER);
    let o: abi::OpenedOutput = r.get(abi::OPEN, ok.as_bytes());
    close(o.section);
    check(r.ask::<abi::OpenedOutput>(abi::OPEN, ok.as_bytes()).err() == Some(INVALID_DEVICE_STATE), format_args!("OPEN twice"));
    let other = Device::open(abi::RENDER);
    check(other.ask::<abi::OpenedOutput>(abi::OPEN, ok.as_bytes()).err() == Some(SHARING_VIOLATION), format_args!("two outputs of one card"));
    check(r.get::<i32>(abi::AMPLIFIER, (-600i32).as_bytes()) == 0, format_args!("the null card's amplifier"));
    let wait = |periods, serial, timeout| {
        let t = now();
        (r.get::<abi::OutputNow>(abi::WAIT, abi::WaitOutput { periods, serial, timeout }.as_bytes()), ms_since(t))
    };
    // Stopped: no period; the serial or the time ends a WAIT.
    let (n, ms) = wait(0, wait(0, 0, 0).0.serial, 60);
    check(n.periods == 0 && n.position == 0 && n.late == 0 && ms >= 59, format_args!("a stopped card: {} periods, {ms} ms", n.periods));
    check(wait(0, n.serial.wrapping_sub(1), LONG_MS).0.periods == 0, format_args!("a serial that moved"));
    for code in [abi::START, abi::START] {
        gives(r.bare(code), SUCCESS, format_args!("START"));
    }
    let n = wait(2, n.serial, LONG_MS).0;
    check(n.periods > 2 && n.position >= 3 * 480 && n.time >= n.period_time && n.period_time > 0, format_args!("{} periods, frame {}", n.periods, n.position));
    for code in [abi::STOP, abi::STOP] {
        gives(r.bare(code), SUCCESS, format_args!("STOP"));
    }
    let n = wait(0, 0, 0).0;
    let m = wait(n.periods, n.serial, 30).0;
    check(m.periods == n.periods && m.position == n.position && u64::from(m.late) <= m.periods, format_args!("a stopped card plays: {}, {}", n.position, m.position));
    cancel(&r, period_waiter, wait_period);
    gives(r.bare(abi::START), SUCCESS, format_args!("START after CANCEL"));
}

fn wait_period(r: &Device) -> Option<i32> {
    let now = |periods, serial, timeout| r.ask::<abi::OutputNow>(abi::WAIT, abi::WaitOutput { periods, serial, timeout }.as_bytes());
    // Polling is a wait too, but one that does not last.
    let serial = r.get::<abi::Outputs>(abi::OUTPUTS, &[]).serial;
    now(u64::MAX, serial, FOREVER).err()
}

extern "system" fn period_waiter(device: usize) -> u32 {
    waiting(device, wait_period)
}
