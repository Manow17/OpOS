//! Changing the screen's size (Phase 8 piece 23): the window manager's side
//! and the calls. The GPU step's screen is a virtio-gpu, which takes any
//! size; what user32, the shell and the compositor make of a change is the
//! joined check's (`xtask/src/gpu/modes.rs`).
//!
//! * `windows_hear_of_another_size`: each top-level window is sent one
//!   WM_DISPLAYCHANGE with the new size, others none; the same size again
//!   is no change; the cursor and its clip stay on the screen, and the work
//!   area is cut to it.
//! * `a_thread_that_never_looks_holds_nobody_up`: the changes go on, and
//!   what was sent waits for it.
//! * `a_mode_on_loan_comes_back`: with the program's end, but not over a
//!   size someone else chose since.
//! * `mode_calls_check_their_arguments`.

use super::{TestResult, Tests};
use crate::arch::idt::InterruptFrame;
use crate::gui::display;
use crate::gui::queue::{self, Filter, Got, Queue};
use crate::gui::resize::{self, TEMPORARY, WM_DISPLAYCHANGE};
use crate::gui::screen::{MODES, ScreenMode};
use crate::gui::wm::{self, Lookup, WM, WS_CAPTION};
use crate::gui::router;
use crate::ntstatus as nt;
use crate::proc::event::Event;
use crate::proc::handle::Object;
use crate::proc::{self, Process};
use alloc::format;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use opos_winabi::user::{ClassInfo, CreateParams, MESSAGE_PARENT};

macro_rules! check {
    ($cond:expr, $($msg:tt)+) => {
        if !$cond {
            return Err(format!($($msg)+));
        }
    };
}

pub const TESTS: Tests = &[
    ("windows_hear_of_another_size", windows_hear_of_another_size),
    ("a_thread_that_never_looks_holds_nobody_up", a_thread_that_never_looks_holds_nobody_up),
    ("a_mode_on_loan_comes_back", a_mode_on_loan_comes_back),
    ("mode_calls_check_their_arguments", mode_calls_check_their_arguments),
];

/// No program has these.
const PID: u64 = 0x7FFF_FFF0;
const TID: u64 = 0x7FFF_FFF4;
const WS_CHILD: u32 = 0x4000_0000;

fn size(width: u32, height: u32) -> ScreenMode {
    ScreenMode { width, height, refresh_mhz: 60_000 }
}

fn resize_to(m: ScreenMode) -> TestResult {
    display::set_mode(m).map_err(|e| format!("{}x{}: {}", m.width, m.height, nt::name(e)))
}

/// Runs `test` on a screen that can change, and puts the size, the work
/// area and the cursor back.
fn on_a_screen(test: impl FnOnce() -> TestResult) -> TestResult {
    let Some(d) = display::get().filter(|d| d.screen().caps() & MODES != 0) else {
        kprintln!("  (the screen has one size: nothing to test)");
        return Ok(());
    };
    let first = d.screen().mode();
    let area = WM.lock().work_area;
    let result = test();
    {
        let mut m = WM.lock();
        router::set_clip(&mut m, None);
        m.work_area = area;
    }
    resize_to(first)?;
    result
}

/// Windows of a program that is not there; they go with this.
struct Windows {
    queue: Arc<Queue>,
    made: Vec<u32>,
}

impl Windows {
    fn new() -> Result<Windows, String> {
        let name: Vec<u16> = "ModeTest".encode_utf16().collect();
        WM.lock().register_class(PID, &ClassInfo { instance: 1, ..Default::default() }, &name).map_err(|e| format!("class: {e:#x}"))?;
        Ok(Windows { queue: queue::new_queue(TID, PID), made: Vec::new() })
    }

    fn make(&mut self, style: u32, parent: u64) -> Result<u32, String> {
        let name: Vec<u16> = "ModeTest".encode_utf16().collect();
        let mut p = CreateParams { style, parent, x: 10, y: 10, cx: 100, cy: 100, ..Default::default() };
        let l = Lookup { name: Some(&name), atom: 0, instance: 1, pid: PID };
        WM.lock().create(&mut p, &l, &self.queue).map_err(|e| format!("window: {e:#x}"))?;
        self.made.push(p.hwnd as u32);
        Ok(p.hwnd as u32)
    }

    /// The messages sent to them so far: window, wParam, lParam.
    fn sent(&self) -> Result<Vec<(u32, u64, u64)>, String> {
        let any = Filter { hwnds: None, min: 0, max: 0, kinds: 0, paint: false };
        let mut all = Vec::new();
        loop {
            match queue::peek(&self.queue, &any, true, false, false, 0).map_err(|e| format!("peek: {e:#x}"))? {
                Got::Sent(s) if s.msg == WM_DISPLAYCHANGE => {
                    all.push((s.hwnd, s.wparam, s.lparam));
                    queue::reply(&self.queue, 0, Vec::new(), false).map_err(|e| format!("reply: {e:#x}"))?;
                }
                Got::None => return Ok(all),
                _ => return Err("another message in the queue".into()),
            }
        }
    }
}

impl Drop for Windows {
    fn drop(&mut self) {
        let mut m = WM.lock();
        for &h in self.made.iter().rev() {
            m.free(h);
        }
        m.process_ending(PID);
        drop(m);
        queue::thread_ending(&self.queue);
    }
}

fn windows_hear_of_another_size() -> TestResult {
    on_a_screen(|| {
        resize_to(size(1280, 800))?;
        let mut w = Windows::new()?;
        let first = w.make(WS_CAPTION, 0)?;
        let second = w.make(WS_CAPTION, 0)?;
        w.make(WS_CHILD, u64::from(first))?;
        w.make(0, MESSAGE_PARENT)?;
        {
            let mut m = WM.lock();
            m.work_area = Some([0, 0, 1280, 700]);
            router::set_position(&mut m, 1270, 790);
            router::set_clip(&mut m, Some([700, 500, 1200, 780]));
            router::set_position(&mut m, 1199, 779);
        }
        resize_to(size(800, 600))?;
        let mut sent = w.sent()?;
        sent.sort_unstable();
        let mut expected = [first, second].map(|h| (h, 32, 800 | 600 << 16));
        expected.sort_unstable();
        check!(sent == expected, "sent: {sent:x?}, not {expected:x?}");
        {
            let m = WM.lock();
            let (clip, area) = (router::clip(&m), m.work_area());
            check!(clip == ([700, 500, 800, 600], true), "the clip is {clip:?}");
            check!(router::position() == (799, 599), "the cursor is at {:?}", router::position());
            check!(area == [0, 0, 800, 600], "the work area is {area:?}");
        }
        resize_to(size(800, 600))?;
        check!(w.sent()?.is_empty(), "the same size was a change");
        // A clip that is off the new screen lets the cursor go anywhere.
        resize_to(size(1920, 1080))?;
        router::set_clip(&mut WM.lock(), Some([1500, 900, 1600, 1000]));
        resize_to(size(640, 480))?;
        let clip = router::clip(&WM.lock());
        check!(clip == ([0, 0, 640, 480], false), "the clip is {clip:?}");
        check!(router::position() == (639, 479), "the cursor is at {:?}", router::position());
        check!(wm::screen() == (640, 480), "the screen is {:?}", wm::screen());
        let sent = w.sent()?.len();
        check!(sent == 4, "{sent} messages for two changes and two windows");
        Ok(())
    })
}

fn a_thread_that_never_looks_holds_nobody_up() -> TestResult {
    on_a_screen(|| {
        let mut w = Windows::new()?;
        for _ in 0..200 {
            w.make(WS_CAPTION, 0)?;
        }
        resize_to(size(640, 480))?;
        w.sent()?;
        for i in 0..50 {
            resize_to([size(800, 600), size(640, 480)][i % 2])?;
        }
        let sent = w.sent()?.len();
        check!(sent == 50 * 200, "{sent} messages waited");
        Ok(())
    })
}

/// A program that has not begun.
fn program() -> Result<Arc<Process>, String> {
    proc::spawn_suspended("w32hello.exe", 0).map(|(p, _)| p).map_err(|e| format!("w32hello.exe: {}", nt::name(e)))
}

fn end(p: &Arc<Process>) -> TestResult {
    proc::terminate(p, 1);
    check!(proc::wait_exit(p, 20_000).is_some(), "a program did not end");
    Ok(())
}

fn is_size(w: i32, h: i32) -> TestResult {
    for _ in 0..10_000 {
        if wm::screen() == (w, h) {
            break;
        }
        crate::sched::sleep_ms(1);
    }
    check!(wm::screen() == (w, h), "the screen is {:?}, not {w}x{h}", wm::screen());
    Ok(())
}

fn a_mode_on_loan_comes_back() -> TestResult {
    let set = |m, p: Option<&Arc<Process>>| resize::set(m, p).map_err(|e| format!("set: {}", nt::name(e)));
    on_a_screen(|| {
        resize_to(size(1280, 800))?;
        // Two loans of one program, then its end.
        let p = program()?;
        set(size(800, 600), Some(&p))?;
        set(size(640, 480), Some(&p))?;
        is_size(640, 480)?;
        end(&p)?;
        is_size(1280, 800)?;
        // A second program takes it over; only its end counts.
        let (p, q) = (program()?, program()?);
        set(size(800, 600), Some(&p))?;
        set(size(1024, 768), Some(&q))?;
        end(&p)?;
        crate::sched::sleep_ms(50);
        is_size(1024, 768)?;
        end(&q)?;
        is_size(1280, 800)?;
        // Someone chose another size for good, or the host did.
        for by_host in [false, true] {
            let p = program()?;
            set(size(800, 600), Some(&p))?;
            if by_host { resize_to(size(1024, 768))? } else { set(size(1024, 768), None)? }
            end(&p)?;
            crate::sched::sleep_ms(50);
            is_size(1024, 768)?;
            set(size(1280, 800), None)?;
        }
        // The host's size comes back, not the one from before the first loan.
        let (p, q) = (program()?, program()?);
        set(size(800, 600), Some(&p))?;
        resize_to(size(1024, 768))?;
        set(size(640, 480), Some(&q))?;
        end(&q)?;
        is_size(1024, 768)?;
        end(&p)?;
        Ok(())
    })
}

fn mode_calls_check_their_arguments() -> TestResult {
    let Some(d) = display::get() else {
        kprintln!("  (no display: nothing to test)");
        return Ok(());
    };
    let first = d.size();
    let p = program()?;
    let add = |o: Object| p.handles.lock().insert(o).map_err(|(e, _)| format!("a handle: {}", nt::name(e)));
    let screen = add(Object::Display(Arc::new(d.open())))?;
    let other = add(Object::Event(Arc::new(Event::new(true, false))))?;
    // SAFETY: a frame is numbers only.
    let frame = |a: [u64; 4]| InterruptFrame { r10: a[0], r9: a[1], rsi: a[2], rdi: a[3], ..unsafe { core::mem::zeroed() } };
    let kernel = resize::changed as *const () as u64;
    let calls = [("list", resize::list_modes as fn(&_, &_) -> _), ("set", resize::set_mode)];
    for (name, call) in calls {
        for (args, expected) in [
            ([0, 0, 0, 0], nt::INVALID_HANDLE),
            ([other, 0, 0, 0], nt::OBJECT_TYPE_MISMATCH),
            ([screen, 0, 100, 0], nt::ACCESS_VIOLATION),
            ([screen, kernel, 100, kernel], nt::ACCESS_VIOLATION),
            ([screen, u64::MAX, u64::MAX, u64::MAX], nt::ACCESS_VIOLATION),
        ] {
            let r = call(&frame(args), &p);
            check!(r == Err(expected), "{name}{args:x?}: {r:x?}, not {}", nt::name(expected));
        }
    }
    check!(TEMPORARY & 3 == 0, "the flag of a loan is one of a listed mode's");
    end(&p)?;
    check!(d.size() == first, "a refused call changed the size");
    Ok(())
}
