//! Every control code of the programs' devices, STREAM and CONTROL: right,
//! wrong, and with wrong lengths. The kernel has started a mixer.

use crate::mixer::PEAK;
use crate::nt::{self, *};
use crate::player::{Player, RING, format};
use core::sync::atomic::{AtomicI32, Ordering};
use opos_winabi::audio as abi;
use opos_winabi::plain::Plain;

/// `code` takes `inp` bytes and gives `out`: with any other length it must
/// do nothing.
pub fn lengths(d: &Device, code: u32, inp: usize, out: usize) {
    let mut buffer = [0u8; 2_048];
    let at = buffer.as_mut_ptr() as usize;
    for (i, o) in [(inp + 1, out), (inp.wrapping_sub(1), out), (0, out), (inp, out + 1), (inp, out.wrapping_sub(1)), (inp, 0)] {
        if (i, o) != (inp, out) && i != usize::MAX && o != usize::MAX {
            gives(d.raw(code, at, i, at, o).0, INFO_LENGTH_MISMATCH, format_args!("code {code:#x} with {i} and {o} bytes"));
        }
    }
    if inp > 0 {
        gives(d.raw(code, KERNEL, inp, at, out).0, ACCESS_VIOLATION, format_args!("code {code:#x} from the kernel's memory"));
    }
}

/// What a thread's wait on a device ended with; 0 while it lasts.
static ENDED: AtomicI32 = AtomicI32::new(0);

/// CANCEL ends the wait that `waiter` makes on the device (and puts into
/// [`ENDED`]), and every later one; `wait` makes one that would last.
pub fn cancel(d: &Device, waiter: extern "system" fn(usize) -> u32, wait: impl Fn(&Device) -> Option<i32>) {
    lengths(d, abi::CANCEL, 0, 0);
    ENDED.store(0, Ordering::Release);
    let t = thread(waiter, d.0 as usize);
    nt::sleep(50);
    check(ENDED.load(Ordering::Acquire) == 0, format_args!("a wait for ever ended: {:#010x}", ENDED.load(Ordering::Acquire)));
    gives(d.bare(abi::CANCEL), SUCCESS, format_args!("CANCEL"));
    check(t.wait(LONG_MS), format_args!("CANCEL ends no wait"));
    gives(ENDED.load(Ordering::Acquire), CANCELLED, format_args!("a cancelled wait"));
    for _ in 0..2 {
        check(wait(d) == Some(CANCELLED), format_args!("a wait after CANCEL"));
        gives(d.bare(abi::CANCEL), SUCCESS, format_args!("CANCEL again"));
    }
}

/// Runs `wait` on the caller's device, for [`cancel`].
pub fn waiting(device: usize, wait: impl Fn(&Device) -> Option<i32>) -> u32 {
    // Not ours to close.
    let d = core::mem::ManuallyDrop::new(Device(device as u64));
    ENDED.store(wait(&d).unwrap_or(1), Ordering::Release);
    0
}

fn wait_change(c: &Device) -> Option<i32> {
    let serial = c.list::<abi::Levels, abi::Session>(abi::LEVELS, 0).0.serial;
    c.ask::<u32>(abi::WAIT_CHANGE, abi::WaitChange { serial, timeout: FOREVER }.as_bytes()).err()
}

extern "system" fn change_waiter(device: usize) -> u32 {
    waiting(device, wait_change)
}

/// Codes that are not the device's.
pub fn foreign(d: &Device, codes: &[u32]) {
    for &c in codes {
        gives(d.bare(c), INVALID_DEVICE_REQUEST, format_args!("code {c:#x} on another device"));
    }
    gives(d.bare(abi::DONE + 4), INVALID_DEVICE_REQUEST, format_args!("an unknown code"));
}

const fn id(n: u8) -> [u8; 16] {
    [n; 16]
}

pub fn run() {
    streams();
    control();
}

fn streams() {
    let ok = format(RING, id(0));
    let s = Device::open(abi::STREAM);
    foreign(&s, &[abi::OUTPUTS, abi::OPEN, abi::WAIT, abi::CANCEL, abi::LEVELS, abi::STREAMS]);
    lengths(&s, abi::FORMAT, 40, 24);
    lengths(&s, abi::EVENT, 8, 0);
    lengths(&s, abi::VOLUME, 32, 0);
    lengths(&s, abi::INFO, 0, 32);
    for code in [abi::START, abi::STOP, abi::RESET] {
        lengths(&s, code, 0, 0);
        gives(s.bare(code), INVALID_DEVICE_STATE, format_args!("code {code:#x} before FORMAT"));
    }
    gives(s.tell(abi::EVENT, &0u64), INVALID_DEVICE_STATE, format_args!("EVENT before FORMAT"));
    gives(s.tell(abi::VOLUME, &[1.0f32; abi::MAX_CHANNELS]), INVALID_DEVICE_STATE, format_args!("VOLUME before FORMAT"));
    check(s.ask::<abi::StreamInfo>(abi::INFO, &[]).err() == Some(INVALID_DEVICE_STATE), format_args!("INFO before FORMAT"));

    let loopback = abi::StreamFormat { sample: abi::SAMPLE_F32, flags: abi::LOOPBACK, ..ok };
    let wrong = [
        abi::StreamFormat { rate: 999, ..ok },
        abi::StreamFormat { rate: 200_001, ..ok },
        abi::StreamFormat { channels: 0, ..ok },
        abi::StreamFormat { channels: 9, ..ok },
        abi::StreamFormat { mask: 1, ..ok },
        abi::StreamFormat { mask: 1 << 18 | 1, ..ok },
        abi::StreamFormat { sample: 0, ..ok },
        abi::StreamFormat { sample: 6, ..ok },
        abi::StreamFormat { ring: 0, ..ok },
        abi::StreamFormat { ring: abi::MAX_RING_BYTES / 4 + 1, ..ok },
        abi::StreamFormat { ring: u32::MAX, ..ok },
        abi::StreamFormat { flags: 2, ..ok },
        abi::StreamFormat { flags: abi::LOOPBACK, ..ok },
        abi::StreamFormat { rate: 44_100, ..loopback },
        abi::StreamFormat { channels: 1, ..loopback },
    ];
    for (n, f) in wrong.iter().enumerate() {
        check(s.ask::<abi::StreamOpened>(abi::FORMAT, f.as_bytes()).err() == Some(INVALID_PARAMETER), format_args!("wrong format {n}"));
    }
    let right = [
        (ok, 4),
        (abi::StreamFormat { rate: 1_000, channels: 1, sample: abi::SAMPLE_U8, ring: abi::MAX_RING_BYTES, ..ok }, 1),
        (abi::StreamFormat { rate: 200_000, channels: 8, mask: 0x63F, sample: abi::SAMPLE_I24, ring: 1, ..ok }, 24),
        (abi::StreamFormat { sample: abi::SAMPLE_I32, mask: 3, ..ok }, 8),
        (loopback, 8),
    ];
    for (f, frame) in right {
        let s = Device::open(abi::STREAM);
        let o: abi::StreamOpened = s.get(abi::FORMAT, f.as_bytes());
        let view = View::new(o.section);
        check(o.frame == frame && o.id != 0 && o.bytes as usize == view.bytes && view.bytes >= abi::RING_DATA + (f.ring * frame) as usize, format_args!("{} bytes of {} a frame", o.bytes, o.frame));
        check(s.ask::<abi::StreamOpened>(abi::FORMAT, f.as_bytes()).err() == Some(INVALID_DEVICE_STATE), format_args!("a second FORMAT"));
        gives(s.tell(abi::EVENT, &o.section), OBJECT_TYPE_MISMATCH, format_args!("a section as the event"));
        close(o.section);
        gives(s.tell(abi::EVENT, &o.section), INVALID_HANDLE, format_args!("a closed handle as the event"));
    }

    // STARTs, STOPs and RESETs that change nothing, and one that may not be.
    let p = Player::new(RING, id(1));
    for code in [abi::STOP, abi::RESET, abi::START, abi::START] {
        gives(p.device.bare(code), SUCCESS, format_args!("code {code:#x}"));
    }
    gives(p.device.bare(abi::RESET), INVALID_DEVICE_STATE, format_args!("RESET of a running stream"));
    check(p.info().state == abi::RUNNING && p.event.wait(LONG_MS), format_args!("a stream without samples has no periods"));
    let starved = p.info().starved;
    check(p.event.wait(LONG_MS) && p.event.wait(LONG_MS) && p.info().starved > starved, format_args!("silence is not counted"));
    gives(p.device.tell(abi::EVENT, &0u64), SUCCESS, format_args!("EVENT 0"));
    p.event.wait(0);
    check(!p.event.wait(50), format_args!("an event that was taken back is set"));
    for code in [abi::STOP, abi::STOP] {
        gives(p.device.bare(code), SUCCESS, format_args!("STOP"));
    }
}

/// Turns the master volume a little later.
extern "system" fn turn(control: usize) -> u32 {
    nt::sleep(50);
    let level = abi::Level { volume: 0.5, muted: 0 };
    // Not ours to close.
    let d = core::mem::ManuallyDrop::new(Device(control as u64));
    d.tell(abi::SET_MASTER, &level) as u32
}

fn control() {
    let c = Device::open(abi::CONTROL);
    foreign(&c, &[abi::START, abi::STOP, abi::OPEN, abi::FORMAT, abi::STREAMS]);
    lengths(&c, abi::OUTPUTS, 0, size_of::<abi::Outputs>());
    lengths(&c, abi::SET_MASTER, 8, 0);
    lengths(&c, abi::SET_SESSION, 32, 0);
    lengths(&c, abi::NAME_SESSION, 144, 0);
    lengths(&c, abi::SET_OUTPUT, 4, 0);
    lengths(&c, abi::WAIT_CHANGE, 8, 4);
    let mut short = [0u8; size_of::<abi::Levels>()];
    let n = short.len();
    gives(c.bytes(abi::LEVELS, &[], &mut short[..n - 1]).0, INFO_LENGTH_MISMATCH, format_args!("LEVELS, short"));
    gives(c.bytes(abi::LEVELS, &[0], &mut short).0, INFO_LENGTH_MISMATCH, format_args!("LEVELS with input"));
    gives(c.raw(abi::OUTPUTS, 0, 0, KERNEL, size_of::<abi::Outputs>()).0, ACCESS_VIOLATION, format_args!("OUTPUTS to the kernel's memory"));

    let levels = || c.list::<abi::Levels, abi::Session>(abi::LEVELS, abi::MAX_SESSIONS);
    let serial = || levels().0.serial;
    let me = process_id();
    let mine = |n: u8| levels().1.into_iter().find(|s| s.process == me && s.id == id(n));

    // The master volume; what sets nothing new moves nothing.
    let before = levels().0.master;
    let quiet = abi::Level { volume: 0.25, muted: 1 };
    let s0 = serial();
    for _ in 0..2 {
        gives(c.tell(abi::SET_MASTER, &quiet), SUCCESS, format_args!("SET_MASTER"));
    }
    let l = levels().0;
    check(l.master.volume == 0.25 && l.master.muted == 1 && l.serial == s0 + 1, format_args!("the master volume; serial {s0}, {}", l.serial));
    gives(c.tell(abi::SET_MASTER, &abi::Level { volume: 1.0, muted: 2 }), INVALID_PARAMETER, format_args!("muted 2"));

    // Sessions: a name makes one.
    let mut name = abi::SessionName { id: id(9), name: [b'x'.into(); 64] };
    gives(c.tell(abi::NAME_SESSION, &name), INVALID_PARAMETER, format_args!("a name without an end"));
    check(mine(9).is_none(), format_args!("a session of a wrong name"));
    name.name[2] = 0;
    gives(c.tell(abi::NAME_SESSION, &name), SUCCESS, format_args!("NAME_SESSION"));
    check(mine(9).is_some_and(|s| s.name[1] == 120 && s.name[2..].iter().all(|&x| x == 0) && s.active == 0 && s.level.volume == 1.0), format_args!("the named session"));
    name.name = [0; 64];
    name.id = id(8);
    let s0 = serial();
    for _ in 0..2 {
        gives(c.tell(abi::NAME_SESSION, &name), SUCCESS, format_args!("NAME_SESSION, empty"));
    }
    check(mine(8).is_some() && serial() == s0 + 1, format_args!("an empty name makes a session, once"));
    let set = abi::SessionLevel { id: id(9), process: me, reserved: 0, level: quiet };
    gives(c.tell(abi::SET_SESSION, &set), SUCCESS, format_args!("SET_SESSION"));
    check(mine(9).is_some_and(|s| s.level.volume == 0.25 && s.level.muted == 1), format_args!("the session's level"));
    gives(c.tell(abi::SET_SESSION, &abi::SessionLevel { reserved: 1, ..set }), INVALID_PARAMETER, format_args!("a reserved field"));
    gives(c.tell(abi::SET_SESSION, &abi::SessionLevel { level: abi::Level { volume: 1.0, muted: 7 }, ..set }), INVALID_PARAMETER, format_args!("muted 7"));
    gives(c.tell(abi::SET_SESSION, &abi::SessionLevel { process: me + 1, ..set }), NOT_FOUND, format_args!("no such session"));
    // A level makes one too, if it is the caller's own; and what the
    // program was last set to is what its next session begins with.
    gives(c.tell(abi::SET_SESSION, &abi::SessionLevel { id: id(7), level: abi::Level { volume: 0.5, muted: 0 }, ..set }), SUCCESS, format_args!("SET_SESSION of a new one"));
    check(mine(7).is_some_and(|s| s.level.volume == 0.5 && s.level.muted == 0 && s.active == 0), format_args!("the session a level made"));
    gives(c.tell(abi::NAME_SESSION, &abi::SessionName { id: id(6), name: [0; 64] }), SUCCESS, format_args!("NAME_SESSION"));
    check(mine(6).is_some_and(|s| s.level.volume == 0.5), format_args!("the program's next session"));
    let full = abi::Level { volume: 1.0, muted: 0 };
    gives(c.tell(abi::SET_SESSION, &abi::SessionLevel { id: id(7), level: full, ..set }), SUCCESS, format_args!("SET_SESSION, back"));

    // A stream that plays in it is seen there, and as loud as the mixer says.
    let p = Player::new(RING, id(9));
    p.start();
    // The first event may be of a pass that did not know of it yet.
    let plays = || p.event.wait(LONG_MS) && mine(9).is_some_and(|s| s.active == 1 && s.peak == PEAK && s.name[0] == 120);
    check((0..10).any(|_| plays()), format_args!("the session that plays"));
    check(levels().0.peak == PEAK, format_args!("the mix's peak"));
    let s0 = serial();
    for _ in 0..2 {
        gives(p.device.tell(abi::VOLUME, &[0.5f32; abi::MAX_CHANNELS]), SUCCESS, format_args!("VOLUME"));
    }
    check(serial() == s0 + 1, format_args!("VOLUME moves the serial once"));
    gives(p.device.bare(abi::STOP), SUCCESS, format_args!("STOP"));
    check(mine(9).is_some_and(|s| s.active == 0 && s.peak == [0.0; 2]), format_args!("the session that stopped"));

    // The outputs.
    let all: abi::Outputs = c.get(abi::OUTPUTS, &[]);
    let chosen = levels().0.chosen;
    let there = &all.outputs[..(all.count as usize).min(abi::MAX_OUTPUTS)];
    check(there.iter().any(|o| o.kind == abi::KIND_NULL && o.plugged == 1 && o.name[0] != 0), format_args!("no null card"));
    gives(c.tell(abi::SET_OUTPUT, &0x7777u32), INVALID_PARAMETER, format_args!("an output that is not there"));
    for o in there.iter().map(|o| o.id).chain([abi::DEFAULT, chosen]) {
        gives(c.tell(abi::SET_OUTPUT, &o), SUCCESS, format_args!("SET_OUTPUT {o:#x}"));
        let l = levels().0;
        check(l.chosen == o && there.iter().any(|x| x.id == l.output), format_args!("output {:#x} for {o:#x}", l.output));
    }

    // Waiting for a change: one that was, none, one that comes.
    let change = |serial, timeout| {
        let t = now();
        (c.get::<u32>(abi::WAIT_CHANGE, abi::WaitChange { serial, timeout }.as_bytes()), ms_since(t))
    };
    let s0 = serial();
    check(change(s0.wrapping_sub(1), LONG_MS).0 == s0, format_args!("a change that was"));
    let (s, ms) = change(s0, 60);
    check(s == s0 && ms >= 59, format_args!("no change: {s0}, {s} after {ms} ms"));
    let t = thread(turn, c.0 as usize);
    let (s, ms) = change(s0, LONG_MS);
    check(s != s0 && ms < u64::from(LONG_MS), format_args!("a change that comes: {s} after {ms} ms"));
    check(t.wait(LONG_MS), format_args!("the thread"));
    gives(c.tell(abi::SET_MASTER, &before), SUCCESS, format_args!("SET_MASTER, back"));
    // CANCEL is the handle's: another one waits on, and the rest works.
    cancel(&c, change_waiter, wait_change);
    let other = Device::open(abi::CONTROL);
    let how = abi::WaitChange { serial: serial(), timeout: 20 };
    check(other.ask::<u32>(abi::WAIT_CHANGE, how.as_bytes()).is_ok(), format_args!("CANCEL on another handle"));
}
