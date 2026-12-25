//! Every code of the device: what it gives, its errors, and what a hostile
//! program tries.

use crate::nt::*;
use alloc::vec;
use alloc::vec::Vec;
use core::sync::atomic::Ordering;
use opos_winabi::gpu as abi;
use opos_winabi::plain::Plain;

const DATA: u64 = 0x1000_0000;

pub fn run() {
    let d = Device::new();
    let adapters = d.adapters();
    check(adapters.last().is_some_and(|a| a.kind == abi::KIND_SOFTWARE), format_args!("no software adapter"));
    before_open(d);
    for a in &adapters {
        let d = Device::on(a.id);
        lengths(d);
        addresses(d);
        memory(d, a);
        fences(d);
        figures(d, a);
        if a.kind == abi::KIND_SOFTWARE {
            no_engine(d);
        } else {
            binds(d, a);
            queues(d);
            priorities(d);
            submits(d, a);
            owner(d);
        }
        close(d.0);
    }
    if let Some(a) = adapters.iter().find(|a| a.kind == abi::KIND_TEST) {
        works(a);
    }
    limits(&adapters[0]);
    close(d.0);
}

/// What needs no OPEN works without, the rest does not.
fn before_open(d: Device) {
    let f = d.fence();
    gives(d.tell(abi::SIGNAL, &abi::FencePoint { fence: f, value: 3 }), SUCCESS, format_args!("SIGNAL before OPEN"));
    gives(d.wait(f, 3, 0), SUCCESS, format_args!("WAIT before OPEN"));
    close(f);
    gives(d.error::<_, abi::NewHandle>(abi::MEMORY, &abi::NewMemory { size: PAGE, flags: 0, reserved: 0 }), INVALID_DEVICE_STATE, format_args!("MEMORY before OPEN"));
    gives(d.error::<_, abi::QueueId>(abi::QUEUE, &abi::NewQueue { kind: 0, priority: 0 }), INVALID_DEVICE_STATE, format_args!("QUEUE before OPEN"));
    gives(d.error::<_, abi::DeviceState>(abi::STATE, &NOTHING), INVALID_DEVICE_STATE, format_args!("STATE before OPEN"));
    gives(d.tell(abi::BIND, &abi::Bind::zeroed()), INVALID_DEVICE_STATE, format_args!("BIND before OPEN"));
    gives(d.tell(abi::SUBMIT, &abi::Submit::zeroed()), INVALID_DEVICE_STATE, format_args!("SUBMIT before OPEN"));
    gives(d.tell(abi::PRIORITY, &abi::Priority { what: abi::PRIORITY_LEVEL, value: 0 }), INVALID_DEVICE_STATE, format_args!("PRIORITY before OPEN"));
    check(d.get::<_, abi::Game>(abi::GAME, &NOTHING).process != u64::from(process_id()), format_args!("this program is in Game Mode"));
    for (id, reserved) in [(0, 0), (77, 0), (u32::MAX, 0), (d.adapters()[0].id, 1)] {
        gives(d.error::<_, abi::Adapter>(abi::OPEN, &abi::OpenAdapter { id, reserved }), INVALID_PARAMETER, format_args!("OPEN of {id}, reserved {reserved}"));
    }
    for code in [0, 1, abi::ADAPTERS + 1, abi::ADAPTERS - 4, abi::GAME + 4, u32::MAX] {
        gives(d.bytes(code, &[], &mut []).0, INVALID_DEVICE_REQUEST, format_args!("code {code:#x}"));
    }
}

/// Every code but the chains', with the bytes it takes and gives.
fn all_codes() -> [(u32, usize, usize); 16] {
    [
        (abi::ADAPTERS, 0, size_of::<abi::Adapters>()),
        (abi::OPEN, size_of::<abi::OpenAdapter>(), size_of::<abi::Adapter>()),
        (abi::MEMORY, size_of::<abi::NewMemory>(), size_of::<abi::NewHandle>()),
        (abi::BIND, size_of::<abi::Bind>(), 0),
        (abi::QUEUE, size_of::<abi::NewQueue>(), size_of::<abi::QueueId>()),
        (abi::SUBMIT, size_of::<abi::Submit>(), 0),
        (abi::FENCE, size_of::<abi::NewFence>(), size_of::<abi::NewHandle>()),
        (abi::VALUE, size_of::<abi::FencePoint>(), 8),
        (abi::SIGNAL, size_of::<abi::FencePoint>(), 0),
        (abi::WAIT, size_of::<abi::WaitPoints>(), size_of::<abi::Waited>()),
        (abi::EVENT, size_of::<abi::FenceEvent>(), 0),
        (abi::STATE, 0, size_of::<abi::DeviceState>()),
        (abi::FIGURES, size_of::<abi::AskFigures>(), size_of::<abi::Figures>()),
        (abi::CANCEL, 0, 0),
        (abi::PRIORITY, size_of::<abi::Priority>(), 0),
        (abi::GAME, 0, size_of::<abi::Game>()),
    ]
}

/// The wrong lengths near a right one.
fn wrong(right: usize) -> Vec<usize> {
    [0, 1, right / 2, right.wrapping_sub(1), right + 1, right + 8, 5000].into_iter().filter(|&n| n != right && n <= 5000).collect()
}

fn lengths(d: Device) {
    let (inp, mut out) = (vec![0u8; 5000], vec![0u8; 5000]);
    for (code, takes, answers) in all_codes() {
        for n in wrong(takes) {
            gives(d.bytes(code, &inp[..n], &mut out[..answers]).0, INFO_LENGTH_MISMATCH, format_args!("code {code:#x} with {n} bytes, not {takes}"));
        }
        for n in wrong(answers) {
            gives(d.bytes(code, &inp[..takes], &mut out[..n]).0, INFO_LENGTH_MISMATCH, format_args!("code {code:#x} for {n} bytes, not {answers}"));
        }
    }
}

/// Buffers that are not the program's.
fn addresses(d: Device) {
    let mut buffer = [0u8; 2048];
    let mine = buffer.as_mut_ptr() as usize;
    for (code, takes, answers) in all_codes() {
        for bad in [KERNEL, 0x10, usize::MAX - 64, 0x7FFF_FFFF_F000] {
            if takes > 0 {
                gives(d.raw(code, bad, takes, mine, answers).0, ACCESS_VIOLATION, format_args!("code {code:#x} from {bad:#x}"));
            }
        }
    }
    for bad in [KERNEL, 0x10, usize::MAX - 64] {
        gives(d.raw(abi::ADAPTERS, 0, 0, bad, size_of::<abi::Adapters>()).0, ACCESS_VIOLATION, format_args!("ADAPTERS to {bad:#x}"));
    }
    // (The handle made for an answer that has no place is the program's loss;
    // it goes with the program.)
    let f = abi::NewFence { value: 0 };
    let s = d.raw(abi::FENCE, f.as_bytes().as_ptr() as usize, size_of::<abi::NewFence>(), KERNEL, size_of::<abi::NewHandle>()).0;
    gives(s, ACCESS_VIOLATION, format_args!("FENCE to {KERNEL:#x}"));
}

fn memory(d: Device, a: &abi::Adapter) {
    for (size, flags, reserved, want) in [
        (0, 0, 0, INVALID_PARAMETER),
        (1, 0, 0, INVALID_PARAMETER),
        (PAGE + 8, 0, 0, INVALID_PARAMETER),
        (u64::MAX, 0, 0, INVALID_PARAMETER),
        (PAGE, 4, 0, INVALID_PARAMETER),
        (PAGE, u32::MAX, 0, INVALID_PARAMETER),
        (PAGE, 0, 1, INVALID_PARAMETER),
        (PAGE, abi::MEMORY_CARD, 0, NOT_SUPPORTED),
        (u64::MAX - PAGE + 1, 0, 0, NO_MEMORY),
        (1 << 63, 0, 0, NO_MEMORY),
        (a.memory + PAGE, 0, 0, NO_MEMORY),
    ] {
        gives(d.error::<_, abi::NewHandle>(abi::MEMORY, &abi::NewMemory { size, flags, reserved }), want, format_args!("MEMORY of {size:#x}, flags {flags:#x}, {reserved}"));
    }
    for flags in [0, abi::MEMORY_SCREEN] {
        let m: abi::NewHandle = d.get(abi::MEMORY, &abi::NewMemory { size: 5 * PAGE, flags, reserved: 0 });
        check(m.size == 5 * PAGE, format_args!("{} bytes made", m.size));
        if let Ok(v) = View::new(m.handle) {
            check(v.bytes as u64 == 5 * PAGE && v.words().iter().all(|w| w.load(Ordering::Relaxed) == 0), format_args!("new memory is not {} zeros: {}", 5 * PAGE, v.bytes));
            v.words()[2559].store(7, Ordering::Relaxed);
        }
        let v = View::new(m.handle);
        check(v.is_ok_and(|v| v.words()[2559].load(Ordering::Relaxed) == 7), format_args!("memory mapped again lost its word"));
        close(m.handle);
        check(View::new(m.handle).is_err(), format_args!("closed memory was mapped"));
    }
}

fn fences(d: Device) {
    let (f, event, m) = (d.fence(), event(), d.memory(1));
    let closed = d.fence();
    close(closed);
    // Handles that are closed, of another type, or no handles at all.
    for (h, want) in [(closed, INVALID_HANDLE), (event, OBJECT_TYPE_MISMATCH), (m, OBJECT_TYPE_MISMATCH), (d.0, OBJECT_TYPE_MISMATCH), (0x7777_7774, INVALID_HANDLE), (u64::MAX, INVALID_HANDLE), (KERNEL as u64, INVALID_HANDLE)] {
        let p = abi::FencePoint { fence: h, value: 0 };
        gives(d.error::<_, u64>(abi::VALUE, &p), want, format_args!("VALUE of {h:#x}"));
        gives(d.tell(abi::SIGNAL, &p), want, format_args!("SIGNAL of {h:#x}"));
        gives(d.wait(h, 0, 0), want, format_args!("WAIT for {h:#x}"));
        gives(d.tell(abi::EVENT, &abi::FenceEvent { fence: h, value: 0, event }), want, format_args!("EVENT for {h:#x}"));
    }
    gives(d.tell(abi::EVENT, &abi::FenceEvent { fence: f, value: 0, event: closed }), INVALID_HANDLE, format_args!("EVENT that is closed"));
    gives(d.tell(abi::EVENT, &abi::FenceEvent { fence: f, value: 0, event: m }), OBJECT_TYPE_MISMATCH, format_args!("EVENT that is memory"));
    gives(d.error::<_, u64>(abi::VALUE, &abi::FencePoint { fence: f, value: 1 }), INVALID_PARAMETER, format_args!("VALUE with a value"));
    // Counts.
    for (count, all) in [(0, 1), (9, 1), (u32::MAX, 0), (1, 2)] {
        let how = abi::WaitPoints { count, all, ..wait_for_all(&[(f, 0)], 0) };
        gives(d.error::<_, abi::Waited>(abi::WAIT, &how), INVALID_PARAMETER, format_args!("WAIT for {count}, all {all}"));
    }
    // An event that is set once the fence is there.
    gives(d.tell(abi::EVENT, &abi::FenceEvent { fence: f, value: 5, event }), SUCCESS, format_args!("EVENT"));
    gives(d.tell(abi::SIGNAL, &abi::FencePoint { fence: f, value: 4 }), SUCCESS, format_args!("SIGNAL"));
    check(!wait_for(event, 0), format_args!("an event was set too early"));
    gives(d.wait(f, 5, 20_000), TIMEOUT, format_args!("WAIT for what does not come"));
    gives(d.wait(f, 5, i64::MAX.min(1)), TIMEOUT, format_args!("the shortest WAIT"));
    gives(d.tell(abi::SIGNAL, &abi::FencePoint { fence: f, value: u64::MAX }), SUCCESS, format_args!("SIGNAL of the highest"));
    check(wait_for(event, 5_000), format_args!("an event was not set"));
    gives(d.wait(f, u64::MAX, i64::MIN), SUCCESS, format_args!("WAIT for the highest"));
    gives(d.wait(f, u64::MAX, i64::MAX), SUCCESS, format_args!("WAIT for the highest"));
    gives(d.tell(abi::SIGNAL, &abi::FencePoint { fence: f, value: 9 }), INVALID_PARAMETER, format_args!("SIGNAL of less"));
    check(d.get::<_, u64>(abi::VALUE, &abi::FencePoint { fence: f, value: 0 }) == u64::MAX, format_args!("VALUE"));
    // CANCEL is for good, on that handle alone.
    let other = Device::new();
    gives(other.tell(abi::CANCEL, &NOTHING), SUCCESS, format_args!("CANCEL"));
    gives(other.wait(f, 1, -1), CANCELLED, format_args!("WAIT after CANCEL"));
    gives(d.wait(f, 1, -1), SUCCESS, format_args!("WAIT after another handle's CANCEL"));
    for h in [f, event, m, other.0] {
        close(h);
    }
}

fn figures(d: Device, a: &abi::Adapter) {
    let ask = |adapter, reserved, process| d.ask::<_, abi::Figures>(abi::FIGURES, &abi::AskFigures { adapter, reserved, process });
    let m = d.memory(7);
    let mine = ask(a.id, 0, u64::from(process_id()));
    check(mine.is_ok_and(|f| f.memory >= 7 * PAGE && f.jobs == 0 && f.resets == 0), format_args!("FIGURES of this program"));
    check(ask(a.id, 0, 0).is_ok_and(|f| f.memory >= 7 * PAGE), format_args!("FIGURES of all"));
    check(ask(a.id, 0, u64::MAX).is_ok_and(|f| f.memory == 0 && f.jobs == 0), format_args!("FIGURES of no program"));
    gives(ask(99, 0, 0).err().unwrap_or(0), INVALID_PARAMETER, format_args!("FIGURES of no adapter"));
    gives(ask(a.id, 1, 0).err().unwrap_or(0), INVALID_PARAMETER, format_args!("FIGURES with something reserved"));
    close(m);
}

fn no_engine(d: Device) {
    let m = d.memory(1);
    gives(d.tell(abi::BIND, &abi::Bind { address: DATA, size: PAGE, memory: m, offset: 0, flags: 0, reserved: 0 }), NOT_SUPPORTED, format_args!("BIND without an engine"));
    gives(d.error::<_, abi::QueueId>(abi::QUEUE, &abi::NewQueue { kind: 0, priority: 0 }), NOT_SUPPORTED, format_args!("QUEUE without an engine"));
    gives(d.tell(abi::SUBMIT, &submit(1, (0, 0), &[], &[])), NOT_SUPPORTED, format_args!("SUBMIT without an engine"));
    close(m);
}

fn binds(d: Device, a: &abi::Adapter) {
    let top = 1 << a.address_bits;
    let (m, event, f, plain) = (d.memory(4), event(), d.fence(), plain_section(4 * PAGE as u32));
    // SECTION_MAP_READ, SECTION_MAP_WRITE.
    let (read_only, write_only) = (duplicate(m, 4), duplicate(m, 2));
    // (Its number is the next that is given: nothing is made after it.)
    let closed = d.memory(1);
    close(closed);
    let good = abi::Bind { address: DATA, size: 4 * PAGE, memory: m, offset: 0, flags: abi::BIND_WRITE, reserved: 0 };
    let wrap = u64::MAX - PAGE + 1;
    for (what, how, want) in [
        ("an address between pages", abi::Bind { address: DATA + 8, ..good }, INVALID_PARAMETER),
        ("a size of half a page", abi::Bind { size: PAGE / 2, ..good }, INVALID_PARAMETER),
        ("a size of nothing", abi::Bind { size: 0, ..good }, INVALID_PARAMETER),
        ("an offset between pages", abi::Bind { size: PAGE, offset: 1, ..good }, INVALID_PARAMETER),
        ("a sum that wraps", abi::Bind { address: wrap, ..good }, INVALID_PARAMETER),
        ("a size that wraps", abi::Bind { size: wrap, ..good }, INVALID_PARAMETER),
        ("the address bits passed", abi::Bind { address: top - PAGE, ..good }, INVALID_PARAMETER),
        ("the address bits passed by far", abi::Bind { address: 1 << 60, ..good }, INVALID_PARAMETER),
        ("the section passed by its size", abi::Bind { size: 5 * PAGE, ..good }, INVALID_PARAMETER),
        ("the section passed by its offset", abi::Bind { offset: PAGE, ..good }, INVALID_PARAMETER),
        ("an offset that wraps", abi::Bind { offset: wrap, ..good }, INVALID_PARAMETER),
        ("an offset that wraps to the start", abi::Bind { offset: wrap, size: PAGE, ..good }, INVALID_PARAMETER),
        ("a flag there is not", abi::Bind { flags: 4, ..good }, INVALID_PARAMETER),
        ("something reserved", abi::Bind { reserved: 1, ..good }, INVALID_PARAMETER),
        ("taking away with an offset", abi::Bind { memory: 0, flags: 0, offset: PAGE, ..good }, INVALID_PARAMETER),
        ("taking away with flags", abi::Bind { memory: 0, ..good }, INVALID_PARAMETER),
        ("taking away past the address bits", abi::Bind { memory: 0, flags: 0, address: top, ..good }, INVALID_PARAMETER),
        ("a plain section", abi::Bind { memory: plain, ..good }, INVALID_PARAMETER),
        ("a closed section", abi::Bind { memory: closed, ..good }, INVALID_HANDLE),
        ("an event", abi::Bind { memory: event, ..good }, OBJECT_TYPE_MISMATCH),
        ("a fence", abi::Bind { memory: f, ..good }, OBJECT_TYPE_MISMATCH),
        ("the device", abi::Bind { memory: d.0, ..good }, OBJECT_TYPE_MISMATCH),
        ("no handle at all", abi::Bind { memory: u64::MAX, ..good }, INVALID_HANDLE),
        ("writing through a read-only handle", abi::Bind { memory: read_only, ..good }, ACCESS_DENIED),
        ("a handle without the right to read", abi::Bind { memory: write_only, ..good }, ACCESS_DENIED),
        ("reading through a read-only handle", abi::Bind { memory: read_only, flags: 0, ..good }, SUCCESS),
        ("the same again, over it", good, SUCCESS),
        ("the highest pages", abi::Bind { address: top - 4 * PAGE, ..good }, SUCCESS),
        ("the lowest pages", abi::Bind { address: 0, flags: abi::BIND_UNCACHED, ..good }, SUCCESS),
        ("the last page", abi::Bind { size: PAGE, offset: 3 * PAGE, ..good }, SUCCESS),
        ("taking away everything", abi::Bind { address: 0, size: top, memory: 0, offset: 0, flags: 0, reserved: 0 }, SUCCESS),
        ("taking away nothing", abi::Bind { memory: 0, flags: 0, ..good }, SUCCESS),
    ] {
        gives(d.tell(abi::BIND, &how), want, format_args!("BIND, {what}"));
    }
    for h in [m, event, f, plain, read_only, write_only] {
        close(h);
    }
}

fn queues(d: Device) {
    for (kind, priority, want) in [(3, 0, INVALID_PARAMETER), (u32::MAX, 0, INVALID_PARAMETER), (0, 2, INVALID_PARAMETER), (0, 1, ACCESS_DENIED), (2, 1, ACCESS_DENIED)] {
        gives(d.error::<_, abi::QueueId>(abi::QUEUE, &abi::NewQueue { kind, priority }), want, format_args!("QUEUE of kind {kind}, priority {priority}"));
    }
    let first = d.queue(abi::QUEUE_GRAPHICS);
    check(first == 1, format_args!("the first queue is {first}"));
    // The codes of the display's owner, from who is not.
    let nothing = [0u8; size_of::<abi::Scan>()];
    for (code, takes, answers) in [
        (abi::SHOWN, size_of::<abi::AskChain>(), size_of::<abi::Shown>()),
        (abi::RELEASE, size_of::<abi::Release>(), 0),
        (abi::LOOK, size_of::<abi::Look>(), size_of::<abi::NewHandle>()),
        (abi::SCAN, size_of::<abi::Scan>(), 0),
        (abi::PLACES, 0, 1024),
    ] {
        let mut out = vec![0u8; answers];
        check(d.bytes(code, &nothing[..takes], &mut out).0 < 0, format_args!("code {code:#x} is the owner's"));
    }
}

/// Classes and levels there are, and those there are not; none is left.
fn priorities(d: Device) {
    for (what, value, want) in [
        (abi::PRIORITY_LEVEL, -7, SUCCESS),
        (abi::PRIORITY_LEVEL, 7, SUCCESS),
        (abi::PRIORITY_LEVEL, 0, SUCCESS),
        (abi::PRIORITY_LEVEL, 8, INVALID_PARAMETER),
        (abi::PRIORITY_LEVEL, i32::MIN, INVALID_PARAMETER),
        (abi::PRIORITY_CLASS, 0, SUCCESS),
        (abi::PRIORITY_CLASS, 4, SUCCESS),
        (abi::PRIORITY_CLASS, 2, SUCCESS),
        (abi::PRIORITY_CLASS, 5, PRIVILEGE_NOT_HELD),
        (abi::PRIORITY_CLASS, 6, INVALID_PARAMETER),
        (abi::PRIORITY_CLASS, -1, INVALID_PARAMETER),
        (2, 0, INVALID_PARAMETER),
        (u32::MAX, 0, INVALID_PARAMETER),
    ] {
        gives(d.tell(abi::PRIORITY, &abi::Priority { what, value }), want, format_args!("PRIORITY {what} of {value}"));
    }
}

/// A queue of high priority is the display's owner's, as long as it is that.
fn owner(d: Device) {
    let high = abi::NewQueue { kind: abi::QUEUE_GRAPHICS, priority: 1 };
    let (display, f) = (own_display(), d.fence());
    let q: abi::QueueId = d.get(abi::QUEUE, &high);
    gives(d.tell(abi::SUBMIT, &submit(q.queue, (0, 0), &[], &[(f, 1)])), SUCCESS, format_args!("SUBMIT on a queue of high priority"));
    gives(d.wait(f, 1, 50_000_000), SUCCESS, format_args!("its end"));
    close(display);
    gives(d.error::<_, abi::QueueId>(abi::QUEUE, &high), ACCESS_DENIED, format_args!("QUEUE of high priority once the display was given back"));
    close(f);
}

fn submits(d: Device, a: &abi::Adapter) {
    let top = 1 << a.address_bits;
    let (f, event, m) = (d.fence(), event(), d.memory(1));
    let closed = d.fence();
    close(closed);
    let good = submit(1, (0, 0), &[], &[(f, 1)]);
    for (what, how, want) in [
        ("queue 0", abi::Submit { queue: 0, ..good }, INVALID_PARAMETER),
        ("a queue there is not", abi::Submit { queue: 2, ..good }, INVALID_PARAMETER),
        ("the last queue there could be", abi::Submit { queue: u32::MAX, ..good }, INVALID_PARAMETER),
        ("9 waits", abi::Submit { waits: 9, ..good }, INVALID_PARAMETER),
        ("all the waits there could be", abi::Submit { waits: u32::MAX, ..good }, INVALID_PARAMETER),
        ("9 signals", abi::Submit { signals: 9, ..good }, INVALID_PARAMETER),
        ("something reserved", abi::Submit { reserved: 1, ..good }, INVALID_PARAMETER),
        ("commands between words", abi::Submit { commands: DATA + 2, length: 32, ..good }, INVALID_PARAMETER),
        ("a length of 3", abi::Submit { commands: DATA, length: 3, ..good }, INVALID_PARAMETER),
        ("a sum that wraps", abi::Submit { commands: u64::MAX - 31, length: 64, ..good }, INVALID_PARAMETER),
        ("a length that wraps", abi::Submit { commands: DATA, length: u64::MAX - 3, ..good }, INVALID_PARAMETER),
        ("the address bits passed", abi::Submit { commands: top - 32, length: 64, ..good }, INVALID_PARAMETER),
        ("nothing, beyond the address bits", abi::Submit { commands: top + 4, ..good }, INVALID_PARAMETER),
        ("waiting for a closed fence", submit(1, (0, 0), &[(closed, 1)], &[(f, 1)]), INVALID_HANDLE),
        ("signalling an event", submit(1, (0, 0), &[], &[(f, 1), (event, 1)]), OBJECT_TYPE_MISMATCH),
        ("signalling memory", submit(1, (0, 0), &[], &[(m, 1)]), OBJECT_TYPE_MISMATCH),
        ("waiting for the device", submit(1, (0, 0), &[(d.0, 1)], &[]), OBJECT_TYPE_MISMATCH),
    ] {
        gives(d.tell(abi::SUBMIT, &how), want, format_args!("SUBMIT, {what}"));
    }
    check(d.get::<_, u64>(abi::VALUE, &abi::FencePoint { fence: f, value: 0 }) == 0, format_args!("a SUBMIT that was refused signalled"));
    gives(d.tell(abi::SUBMIT, &good), SUCCESS, format_args!("SUBMIT of nothing"));
    gives(d.wait(f, 1, 50_000_000), SUCCESS, format_args!("its end"));
    // A handle to the device that was closed.
    let gone = Device::on(a.id);
    close(gone.0);
    gives(gone.tell(abi::SUBMIT, &good), INVALID_HANDLE, format_args!("SUBMIT on a closed device"));
    let state: abi::DeviceState = d.get(abi::STATE, &NOTHING);
    check((state.state, state.queue, state.address) == (abi::DEVICE_WELL, 0, 0), format_args!("STATE {}", state.state));
    for h in [f, event, m] {
        close(h);
    }
}

/// A job from a program's own memory to its own memory.
fn works(a: &abi::Adapter) {
    let d = Device::on(a.id);
    let (m, f) = (d.memory(2), d.fence());
    gives(d.tell(abi::BIND, &abi::Bind { address: DATA, size: 2 * PAGE, memory: m, offset: 0, flags: abi::BIND_WRITE, reserved: 0 }), SUCCESS, format_args!("BIND"));
    if let Ok(v) = View::new(m) {
        v.words()[100].store(0x55AA, Ordering::Release);
        for (i, kind) in [abi::QUEUE_GRAPHICS, abi::QUEUE_COMPUTE, abi::QUEUE_COPY].into_iter().enumerate() {
            let to = 600 + i;
            let bytes = write(v.words(), 0, &[[COPY, DATA + 8 * to as u64, DATA + 800, 8], [WRITE, DATA + PAGE, i as u64 + 1, 0]]);
            let point = [(f, i as u64 + 1)];
            gives(d.tell(abi::SUBMIT, &submit(d.queue(kind), (DATA, bytes), &[], &point)), SUCCESS, format_args!("SUBMIT"));
            gives(d.wait(f, point[0].1, 100_000_000), SUCCESS, format_args!("a job's end"));
            let got = (v.words()[to].load(Ordering::Acquire), v.words()[512].load(Ordering::Acquire));
            check(got == (0x55AA, i as u64 + 1), format_args!("a job on a queue of kind {kind} wrote {:#x} and {}", got.0, got.1));
        }
    }
    // The device closes first; its memory and fence last.
    close(d.0);
    close(m);
    let other = Device::new();
    check(other.get::<_, u64>(abi::VALUE, &abi::FencePoint { fence: f, value: 0 }) == 3, format_args!("a fence after its device"));
    close(other.0);
    close(f);
}

/// As many as there may be, and one more.
fn limits(a: &abi::Adapter) {
    if a.kind == abi::KIND_SOFTWARE {
        return;
    }
    let d = Device::on(a.id);
    for i in 1..=abi::MAX_QUEUES as u32 {
        check(d.queue(i % 3) == i, format_args!("queue {i}"));
    }
    check(d.error::<_, abi::QueueId>(abi::QUEUE, &abi::NewQueue { kind: 0, priority: 0 }) < 0, format_args!("a queue too many"));
    // Jobs without end, all held: refused at some time, and the device lives.
    let gate = d.fence();
    let mut held = 0;
    while held < 100_000 && d.tell(abi::SUBMIT, &submit(1 + held % 64, (0, 0), &[(gate, 1)], &[(gate, 1); 8])) == SUCCESS {
        held += 1;
    }
    check((1000..100_000).contains(&held), format_args!("{held} jobs were held"));
    let (f, event) = (d.fence(), event());
    let mut events = 0;
    while events < 100_000 && d.tell(abi::EVENT, &abi::FenceEvent { fence: f, value: 1, event }) == SUCCESS {
        events += 1;
    }
    check((1000..100_000).contains(&events), format_args!("{events} events wait for a fence"));
    let mut devices = Vec::new();
    while devices.len() < 1000 {
        let d = Device::new();
        devices.push(d);
        if d.ask::<_, abi::Adapter>(abi::OPEN, &abi::OpenAdapter { id: a.id, reserved: 0 }).is_err() {
            break;
        }
    }
    check((16..1000).contains(&devices.len()), format_args!("{} devices", devices.len()));
    for d in devices.into_iter().chain([d]) {
        close(d.0);
    }
    // The jobs' ends raised the gate.
    let d = Device::new();
    gives(d.wait(gate, 1, 100_000_000), SUCCESS, format_args!("the fence of jobs whose device was closed"));
    for h in [gate, f, event, d.0] {
        close(h);
    }
}
