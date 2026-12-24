//! Numbers no program should pass: each is an error and changes nothing.

use super::super::gpu::rig::{Nothing, failed, make};
use super::rig::{Compositor, Stage, Window, leaves_nothing, present};
use super::{TestResult, check};
use crate::gpu::{abi, chain};
use crate::mm::section::DataSection;
use crate::mm::aspace::prot;
use crate::ntstatus::{self as nt, NtStatus};
use crate::proc::event::Event;
use crate::proc::handle::Object;
use crate::syscall::section::{SectionHandle, SectionObject};
use alloc::sync::Arc;

type Change<T> = &'static dyn Fn(&mut T);

pub fn numbers() -> TestResult {
    leaves_nothing(|| {
        let stage = Stage::new()?;
        let window = stage.window()?;
        chains(&stage, &window)?;
        presents(&stage, &window)
    })
}

fn chains(stage: &Stage, window: &Window) -> TestResult {
    let (good, memory) = stage.asks(window)?;
    let end = memory.bytes();
    let wrong: &[(&str, Change<abi::NewChain>)] = &[
        ("no window", &|c| c.window = 0),
        ("a window there is not", &|c| c.window = 0xFFFF_FFFF),
        ("a window's number with more bits", &|c| c.window |= 1 << 40),
        ("the desktop", &|c| c.window = 0x0001_0001),
        ("width 0", &|c| c.width = 0),
        ("height 0", &|c| c.height = 0),
        ("a row longer than the stride", &|c| c.width = 65),
        ("the greatest width", &|c| c.width = u32::MAX),
        ("a width whose row wraps to 0", &|c| c.width = 1 << 30),
        ("a width past the greatest", &|c| (c.width, c.stride, c.height) = (16385, 65600, 1)),
        ("a height past the greatest", &|c| (c.height, c.stride, c.width) = (16385, 0, 1)),
        ("the greatest height", &|c| c.height = u32::MAX),
        ("a stride of 0", &|c| c.stride = 0),
        ("a stride that is not a multiple of 64", &|c| c.stride = 260),
        ("a stride below a wide pixel's row", &|c| c.format = 10),
        ("the greatest stride", &|c| c.stride = u32::MAX - 63),
        ("the greatest stride and height", &|c| (c.stride, c.height) = (u32::MAX - 63, 16384)),
        ("no format", &|c| c.format = 0),
        ("a format of blocks", &|c| c.format = 71),
        ("the greatest format", &|c| c.format = u32::MAX),
        ("one picture", &|c| (c.buffers, c.memory, c.offset) = (1, [c.memory[0], 0, 0, 0], [0; 4])),
        ("no pictures", &|c| (c.buffers, c.memory, c.offset) = (0, [0; 4], [0; 4])),
        ("five pictures", &|c| c.buffers = 5),
        ("the greatest number of pictures", &|c| c.buffers = u32::MAX),
        ("something reserved", &|c| c.reserved = 1),
        ("memory for a picture there is not", &|c| c.memory[3] = c.memory[0]),
        ("an offset for a picture there is not", &|c| c.offset[3] = 64),
        ("an offset that is not a multiple of 64", &|c| c.offset[1] = 32),
        ("an offset whose sum wraps", &|c| c.offset[2] = u64::MAX - 63),
        ("an offset whose sum wraps to a small one", &|c| c.offset[0] = 0u64.wrapping_sub(256 * 40)),
        ("the greatest offset of a sign", &|c| c.offset[0] = 1 << 63),
    ];
    let make_one = |how: &abi::NewChain| stage.call::<_, abi::ChainId>(abi::CHAIN, how).map(|c| c.chain);
    for (what, change) in wrong {
        let mut how = good;
        change(&mut how);
        gives(make_one(&how).map(|_| ()), nt::INVALID_PARAMETER, what)?;
    }
    // The section's end, to the byte (the last row has no gap after it).
    let last = end - 256 * 48;
    for (offset, width, fits) in [(last, 64, true), (last + 64, 64, false), (last + 64, 48, true), (last + 64, 49, false), (end, 64, false)] {
        let mut how = good;
        (how.offset[2], how.width) = (offset, width);
        let r = make_one(&how);
        check!(r.is_ok() == fits, "a row of {width} at {offset:#x} of {end:#x}: {:?}", r.map_err(nt::name));
    }
    // What is no memory of an engine's, or no fence.
    let p = &stage.program;
    let plain = DataSection::memory(end, prot::READWRITE, false).map_err(failed("a section"))?;
    let plain = p.give(Object::Section(Arc::new(SectionHandle { object: Arc::new(SectionObject::Data(plain)), access: 0xF001F })))?;
    let event = p.give(Object::Event(Arc::new(Event::new(true, false))))?;
    let closed = make(p, stage.device, 9).map_err(failed("MEMORY"))?.handle;
    p.close(closed);
    for (what, memory, released, want) in [
        ("a plain section", plain, good.released, nt::INVALID_PARAMETER),
        ("a closed section", closed, good.released, nt::INVALID_HANDLE),
        ("no section", 0, good.released, nt::INVALID_HANDLE),
        ("a fence for a section", good.released, good.released, nt::OBJECT_TYPE_MISMATCH),
        ("no fence", good.memory[1], 0, nt::INVALID_HANDLE),
        ("an event for the fence", good.memory[1], event, nt::OBJECT_TYPE_MISMATCH),
        ("the device for the fence", good.memory[1], stage.device, nt::OBJECT_TYPE_MISMATCH),
    ] {
        let mut how = good;
        (how.memory[1], how.released) = (memory, released);
        gives(make_one(&how).map(|_| ()), want, what)?;
    }
    // Windows that are not the desktop's.
    let child = stage.window_in(window.handle)?;
    let inside = abi::NewChain { window: child.handle, ..good };
    gives(make_one(&inside).map(|_| ()), nt::NOT_SUPPORTED, "a window inside another")?;
    // Every format, the most pictures.
    for (format, stride) in [(87, 256), (88, 256), (28, 256), (24, 256), (10, 512)] {
        let mut how = abi::NewChain { format, stride, height: 24, buffers: 4, ..good };
        how.memory[3] = how.memory[0];
        check!(make_one(&how).is_ok(), "format {format} was refused");
    }
    Ok(())
}

fn presents(stage: &Stage, window: &Window) -> TestResult {
    let c = stage.chain(window)?;
    let device = Stage::open(&stage.program)?;
    c.present(7, 0, (0, 0)).map_err(failed("PRESENT"))?;
    let wrong: &[(&str, Change<abi::Present>)] = &[
        ("no chain", &|p| p.chain = 0),
        ("a chain there is not", &|p| p.chain += 1),
        ("the greatest chain", &|p| p.chain = u32::MAX),
        ("a picture there is not", &|p| p.buffer = 3),
        ("the greatest picture", &|p| p.buffer = u32::MAX),
        ("a flag there is not", &|p| p.flags = 2),
        ("something reserved", &|p| p.reserved = 1),
        ("serial 0", &|p| p.serial = 0),
        ("a serial that goes back", &|p| p.serial = 6),
        ("the same serial", &|p| p.serial = 7),
        ("17 rectangles", &|p| p.count = 17),
        ("the greatest number of rectangles", &|p| p.count = u32::MAX),
        ("damage left of the picture", &|p| p.damage[0] = [-1, 0, 4, 4]),
        ("damage above it", &|p| p.damage[0] = [0, -1, 4, 4]),
        ("damage right of it", &|p| p.damage[0] = [0, 0, 65, 4]),
        ("damage below it", &|p| p.damage[0] = [0, 0, 4, 49]),
        ("damage far outside", &|p| p.damage[0] = [i32::MIN, i32::MIN, i32::MAX, i32::MAX]),
        ("empty damage", &|p| p.damage[0] = [4, 4, 4, 8]),
        ("damage inside out", &|p| p.damage[0] = [8, 8, 4, 4]),
        ("damage that is wrong only at the end", &|p| (p.count, p.damage) = (16, core::array::from_fn(|i| [0, 0, if i == 15 { 65 } else { 64 }, 48]))),
    ];
    let mut good = present(c.chain, 8, 0, (0, 0));
    (good.count, good.damage[0]) = (1, [0, 0, 64, 48]);
    for (what, change) in wrong {
        let mut how = good;
        change(&mut how);
        gives(c.tell(&how), nt::INVALID_PARAMETER, what)?;
    }
    let mut how = good;
    how.ready = abi::FencePoint { fence: c.memory.handle, value: 1 };
    gives(c.tell(&how), nt::OBJECT_TYPE_MISMATCH, "a section for a fence")?;
    how.ready.fence = 0xFFFF_FFF0;
    gives(c.tell(&how), nt::INVALID_HANDLE, "a fence there is not")?;
    gives(stage.program.call::<_, Nothing>(device, abi::PRESENT, &good).map(|_| ()), nt::INVALID_PARAMETER, "another device's chain")?;
    // None of them took a place or a serial.
    check!(c.freed() == 0 && chain::of_window(window.handle).is_some_and(|x| x.id == c.chain));
    good.serial = u64::MAX;
    c.tell(&good).map_err(failed("PRESENT of the last serial"))?;
    gives(c.tell(&good), nt::INVALID_PARAMETER, "a serial after the last")?;
    c.frees(7)
}

/// Another program's window and chain; the compositor's calls from who is
/// not it; a device that was never opened; lengths.
pub fn calls_of_others() -> TestResult {
    leaves_nothing(|| {
        let (one, two) = (Stage::new()?, Stage::new()?);
        let window = one.window()?;
        let (how, _memory) = two.asks(&window)?;
        gives(two.call::<_, abi::ChainId>(abi::CHAIN, &how).map(|_| ()), nt::ACCESS_DENIED, "another's window")?;
        let c = one.chain(&window)?;
        c.present(1, 0, (0, 0)).map_err(failed("PRESENT"))?;
        gives(two.tell(abi::PRESENT, &present(c.chain, 2, 0, (0, 0))), nt::INVALID_PARAMETER, "another's chain")?;
        let compositor = Compositor::new()?;
        let (ask, look, release) = (abi::AskChain { window: window.handle }, abi::Look { chain: c.chain, buffer: 1 }, abi::Release { chain: c.chain, reserved: 0, serial: 1 });
        for stage in [&one, &two] {
            gives(stage.call::<_, abi::Shown>(abi::SHOWN, &ask).map(|_| ()), nt::ACCESS_DENIED, "SHOWN")?;
            gives(stage.call::<_, abi::NewHandle>(abi::LOOK, &look).map(|_| ()), nt::ACCESS_DENIED, "LOOK")?;
            gives(stage.tell(abi::RELEASE, &release), nt::ACCESS_DENIED, "RELEASE")?;
        }
        // The compositor's own mistakes.
        gives(compositor.release(c.chain, 0), nt::INVALID_PARAMETER, "RELEASE before SHOWN")?;
        check!(compositor.shown(&window)?.serial == 1);
        gives(compositor.release(c.chain, u64::MAX), nt::INVALID_PARAMETER, "RELEASE of the greatest serial")?;
        gives(compositor.release(c.chain + 1, 1), nt::INVALID_PARAMETER, "RELEASE of no chain")?;
        gives(compositor.0.tell(abi::RELEASE, &abi::Release { reserved: 1, ..release }), nt::INVALID_PARAMETER, "RELEASE with something reserved")?;
        gives(compositor.look(c.chain, 3).map(|_| ()), nt::INVALID_PARAMETER, "LOOK at no picture")?;
        gives(compositor.look(0, 0).map(|_| ()), nt::INVALID_PARAMETER, "LOOK at no chain")?;
        for window in [0, u64::MAX, 0x0001_0001, window.handle | 1 << 33] {
            let s: abi::Shown = compositor.0.call(abi::SHOWN, &abi::AskChain { window }).map_err(failed("SHOWN"))?;
            check!(s.chain == 0, "window {window:#x} shows chain {}", s.chain);
        }
        // A handle that was never opened, and lengths.
        let closed = one.program.open()?;
        gives(one.program.call::<_, abi::ChainId>(closed, abi::CHAIN, &c.how).map(|_| ()), nt::INVALID_DEVICE_STATE, "CHAIN before OPEN")?;
        gives(one.program.call::<_, Nothing>(closed, abi::PRESENT, &present(c.chain, 2, 0, (0, 0))).map(|_| ()), nt::INVALID_DEVICE_STATE, "PRESENT before OPEN")?;
        for code in [abi::CHAIN, abi::PRESENT, abi::SHOWN, abi::RELEASE, abi::LOOK] {
            for stage in [&one, &compositor.0] {
                gives(stage.tell(code, &0u32), nt::INFO_LENGTH_MISMATCH, "a short call")?;
            }
        }
        Ok(())
    })
}

fn gives(r: Result<(), NtStatus>, want: NtStatus, what: &str) -> TestResult {
    let got = r.err().map_or("success", nt::name);
    check!(got == nt::name(want), "{what}: {got}, not {}", nt::name(want));
    Ok(())
}
