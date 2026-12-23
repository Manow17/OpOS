//! Self-tests of raw input and the captured mouse (Phase 7,
//! piece 13).
//!
//! * `raw_input_reaches_a_program`: a program that clipped and hid the
//!   cursor gets every count of its mice as WM_INPUT, unaccelerated and
//!   in order, while the cursor stands at the edge of the clip.

use super::{TestResult, Tests};
use crate::drivers::usb;
use crate::gui::wm::WM;
use crate::gui::{input, rawinput, router};
use crate::{fwcfg, proc, sched, time};
use alloc::format;
use opos_winabi::gui as abi;
use opos_winabi::rawinput as raw;

pub const TESTS: Tests = &[("raw_input_reaches_a_program", raw_input_reaches_a_program)];

macro_rules! check {
    ($cond:expr) => {
        if !$cond {
            return Err(format!("check failed: {}", stringify!($cond)));
        }
    };
    ($cond:expr, $($msg:tt)+) => {
        if !$cond {
            return Err(format!($($msg)+));
        }
    };
}

/// Mouse events each part of w32raw.exe reads, and the motion of each (the
/// program has the same numbers).
const EVENTS: u32 = 2000;
fn motion(i: u32) -> (i32, i32) {
    (1 + (i % 7) as i32, (i % 3) as i32 - 1)
}

/// Waits (10 s at most) until `done`.
fn until(what: &str, done: impl Fn() -> bool) -> TestResult {
    let end = time::now_us() + 10_000_000;
    while !done() {
        check!(time::now_us() < end, "{what}: not within 10 s");
        sched::sleep_ms(1);
    }
    Ok(())
}

/// The motion of one part from the USB device with raw input handle
/// `handle` (0: from the PS/2 mouse), in bursts the queue has room for.
fn burst(handle: u32) -> TestResult {
    let taken = || router::cursor().events;
    let before = taken();
    let device = if handle == 0 { abi::DEVICE_PS2 } else { abi::DEVICE_USB };
    for i in 0..EVENTS {
        let (x, y) = motion(i);
        input::pointer_from(handle, device, abi::MOUSE_MOVE_RELATIVE, x, y, 0, 0, 0);
        if i % 256 == 255 || i == EVENTS - 1 {
            until("the raw input thread takes a burst", || taken() - before > u64::from(i))?;
        }
    }
    Ok(())
}

/// The key that ends a part (A).
fn end_part() {
    input::key(0x1E, 0, abi::DEVICE_PS2);
    input::key(0x1E, abi::KEY_BREAK, abi::DEVICE_PS2);
}

/// w32raw.exe reads raw input as a 3D game does, with the cursor hidden and
/// pushed against the edge of its clip (it checks what it gets); here are
/// its mice.
fn raw_input_reaches_a_program() -> TestResult {
    check!(usb::wait_idle(20_000), "USB devices were still being enumerated after 20 s");
    let p = proc::spawn("w32raw.exe", 0).map_err(|e| format!("spawn w32raw.exe: {e:#x}"))?;
    let mouse = || rawinput::registered(p.pid, raw::USAGE_MOUSE);
    let run = || -> TestResult {
        until("the program registers", || mouse().is_some())?;
        burst(0)?;
        // A device's own packets come through the same way.
        if fwcfg::has_flag("opos.inject") {
            let x0 = router::cursor().motion_x;
            kprintln!("OPOS-INJECT rel:300:0");
            until("the injected motion", || router::cursor().motion_x - x0 >= 300)?;
        } else {
            input::pointer(300, 0, 0, 0, 0, abi::DEVICE_PS2);
        }
        check!(router::cursor().shape == 0, "the cursor shows: shape {}", router::cursor().shape);
        check!(router::clip(&WM.lock()).1, "the cursor is not clipped");
        end_part();

        until("the program registers again", || mouse().is_some_and(|f| f & raw::RIDEV_NOLEGACY == raw::RIDEV_NOLEGACY))?;
        let handle = rawinput::attach(raw::RawDevice { kind: raw::TYPE_MOUSE, bus: abi::DEVICE_USB.into(), buttons: 5, ..Default::default() });
        let sent = burst(handle);
        rawinput::detach(handle);
        end_part();
        sent
    };
    let ran = run();
    let status = proc::wait_exit(&p, if ran.is_ok() { 90_000 } else { 0 });
    if status.is_none() {
        proc::terminate(&p, 1);
    }
    ran?;
    check!(status == Some(0), "w32raw.exe exited with {status:?}: failed checks");
    check!(router::cursor().shape != 0, "the cursor stays hidden after the program");
    check!(!router::clip(&WM.lock()).1, "the clip outlives the program");
    Ok(())
}
