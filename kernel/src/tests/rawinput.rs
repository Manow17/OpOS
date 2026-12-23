//! Self-tests of raw input and the captured mouse (Phase 7,
//! piece 13).
//!
//! * `raw_input_reaches_a_program`: a program that clipped and hid the
//!   cursor gets every count of its mice as WM_INPUT, unaccelerated and
//!   in order, while the cursor stands at the edge of the clip.
//! * `a_key_goes_up_behind_a_full_queue`: more raw input than a queue
//!   holds, for a thread that does not look at it, costs no key's release.
//! * `a_hot_key_outlives_its_release`: the thread of a hot key may still
//!   take the foreground after the user let the keys go.

use super::{TestResult, Tests};
use crate::drivers::usb;
use crate::gui::queue::{self, Filter, Got, Input};
use crate::gui::wm::{HotKey, WM};
use crate::gui::{input, rawinput, router};
use crate::{fwcfg, proc, sched, time};
use alloc::format;
use opos_winabi::gui as abi;
use opos_winabi::rawinput as raw;
use opos_winabi::user;

pub const TESTS: Tests =
    &[
        ("raw_input_reaches_a_program", raw_input_reaches_a_program),
        ("a_key_goes_up_behind_a_full_queue", a_key_goes_up_behind_a_full_queue),
        ("a_hot_key_outlives_its_release", a_hot_key_outlives_its_release),
    ];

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

/// W goes down, a mouse makes more raw input than the queue holds, and W
/// goes up: the thread that looks at its queue only then finds W released.
fn a_key_goes_up_behind_a_full_queue() -> TestResult {
    const W: u8 = 0x57;
    const WM_KEYDOWN: u32 = 0x100;
    const WM_KEYUP: u32 = 0x101;
    let q = queue::new_queue(0, 0);
    let key = |msg| Input { hwnd: 1, msg, wparam: W.into(), lparam: 1, x: 0, y: 0, time: 0, flags: 0, coalesce: false, vk: W, leave: 0, leave_nc: false };
    let motion = rawinput::mouse_bytes(&abi::InputEvent { kind: abi::INPUT_MOUSE, x: 1, ..input::EMPTY });
    queue::post_input(&q, key(WM_KEYDOWN));
    for _ in 0..queue::POST_LIMIT + 10 {
        queue::post_raw(&q, 1, raw::RIM_INPUT, &motion, (0, 0), 0);
    }
    queue::post_input(&q, key(WM_KEYUP));

    let any = Filter { hwnds: None, min: 0, max: 0, kinds: 0, paint: false };
    let (mut keys, mut raws) = ([0; 2], 0);
    loop {
        match queue::peek(&q, &any, true, false, false, 0).map_err(|e| format!("peek: {e:#x}"))? {
            Got::None => break,
            Got::Input(m, _) if m.message == WM_KEYDOWN => keys[0] += 1,
            Got::Input(m, _) if m.message == WM_KEYUP => keys[1] += 1,
            Got::Posted(m) if m.message == raw::WM_INPUT => raws += 1,
            _ => return Err("another message in the queue".into()),
        }
    }
    check!(keys == [1, 1], "W went down {} times and up {} times", keys[0], keys[1]);
    check!(queue::key_state(&q, W) & 0x80 == 0, "W is still down");
    check!(raws == queue::POST_LIMIT, "{raws} WM_INPUTs waited, not {}", queue::POST_LIMIT);
    Ok(())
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

/// Ctrl+Win+V, a hot key of one thread while another has the foreground:
/// who releases the keys at once has not turned to the program in front.
fn a_hot_key_outlives_its_release() -> TestResult {
    const FRONT: u64 = u64::MAX - 1;
    const OWNER: u64 = u64::MAX;
    let mut m = WM.lock();
    let before = (m.fg_thread, m.input_thread);
    m.fg_thread = FRONT;
    m.hotkeys.push(HotKey { hwnd: 0, tid: OWNER, queue: queue::new_queue(OWNER, 0), id: 1, mods: user::MOD_CONTROL | user::MOD_WIN, vk: b'V' });
    let mut seen = [0; 7];
    let (ctrl, win, v, up) = ((0x1D, 0), (0x5B, abi::KEY_E0), (0x2F, 0), abi::KEY_BREAK);
    for (i, (key, flags)) in [(ctrl, 0), (win, 0), (v, 0), (v, up), (win, up), (ctrl, up)].into_iter().enumerate() {
        router::key(&mut m, &abi::InputEvent { kind: abi::INPUT_KEYBOARD, code: key.0, flags: key.1 | flags, ..input::EMPTY });
        seen[i] = m.input_thread;
    }
    // Any other key is the front program's again.
    for flags in [0, up] {
        router::key(&mut m, &abi::InputEvent { kind: abi::INPUT_KEYBOARD, code: v.0, flags, ..input::EMPTY });
    }
    seen[6] = m.input_thread;
    m.hotkeys.retain(|k| k.tid != OWNER);
    (m.fg_thread, m.input_thread) = before;
    drop(m);
    check!(seen == [FRONT, FRONT, OWNER, OWNER, OWNER, OWNER, FRONT], "the last input was, in turn, of {seen:x?}");
    Ok(())
}
