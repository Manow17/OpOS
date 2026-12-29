//! A program that presents from memory (`opcomp presents`, in
//! `desktop/compositor/src/presenttest.rs`), with memory and fences of the
//! GPU device: two of the joined checks of Phase 8. And a program that
//! animates the screen and is killed while the screen's size changes.

use super::super::{TestResult, Tests};
use super::screens::soon;
use crate::gui::display::{self, Display};
use crate::gui::screen::{MODES, ScreenMode};
use crate::ntstatus as nt;
use crate::proc::event::Event;
use crate::proc::handle::Object;
use crate::proc::{self, Process, names};
use crate::sched::{self, Semaphore};
use crate::{console, mm::pmm, time};
use alloc::format;
use alloc::string::String;
use alloc::sync::Arc;
use core::sync::atomic::{AtomicU32, Ordering};

pub const TESTS: Tests = &[
    ("presents_late_or_never", presents_late_or_never),
    ("owner_killed_after_a_present", owner_killed_after_a_present),
    ("owner_killed_in_a_change_of_the_size", owner_killed_in_a_change_of_the_size),
];

fn spawn(args: &str) -> Result<Arc<Process>, String> {
    proc::spawn_args("opcomp.exe", args).map_err(|e| format!("spawn opcomp.exe {args}: {}", nt::name(e)))
}

/// Says how `check` went; what waits for another piece is no failure.
fn answer(check: &str, supported: bool) {
    kprintln!("{} {check}", if supported { "OPOS-CHECKED" } else { "OPOS-UNSUPPORTED" });
}

/// The display is the console's again, and the console is on it.
fn console_is_back(d: &Display) -> TestResult {
    check!(!d.is_owned() && display::owner().is_none(), "the display still has an owner");
    check!(!d.present_waits(), "a picture still waits");
    check!(!console::is_suspended() && soon(|| d.console_waits().is_none()), "the console did not come back");
    let [w, h] = d.size();
    let corner = d.read_pixel(w - 1, h - 1);
    check!(corner == console::BG, "the last pixel is {corner:#x}, not the console's");
    Ok(())
}

fn presents_late_or_never() -> TestResult {
    let Some(d) = display::get() else {
        kprintln!("  (no display: nothing to test)");
        return Ok(());
    };
    let p = spawn("presents")?;
    let Some(status) = proc::wait_exit(&p, 90_000) else {
        proc::terminate(&p, 1);
        return Err("opcomp.exe presents did not end within 90 s".into());
    };
    let supported = status as u32 != nt::NOT_SUPPORTED as u32;
    check!(status == 0 || !supported, "opcomp.exe presents: {status:#x} check(s) failed");
    console_is_back(&d)?;
    answer("14-presents-late-or-never", supported);
    Ok(())
}

fn owner_killed_after_a_present() -> TestResult {
    const CHECK: &str = "14-owner-killed-after-a-present";
    let Some(d) = display::get() else {
        kprintln!("  (no display: nothing to test)");
        return Ok(());
    };
    let event = Arc::new(Event::new(true, false));
    let _name = names::create("OpOS-PresentCheck", false, false, names::Kind::Event, || Object::Event(event.clone()))
        .map_err(|e| format!("creating the event: {}", nt::name(e)))?;
    let mut free = 0;
    // The first start leaves pages of the program in the file cache.
    for round in 0..3 {
        let before = d.stats().presents;
        let p = spawn("presents killed")?;
        // Its picture is on the screen, was given to it once more, and the
        // next waits for ever.
        let there = soon(|| p.has_exited() || (d.stats().presents > before + 1 && d.present_waits()));
        if p.has_exited() && p.exit_status() == nt::NOT_SUPPORTED {
            answer(CHECK, false);
            return Ok(());
        }
        let owner = display::owner();
        // (A screen that flips does not have the picture on its canvas.)
        let seen = super::super::xe_display::first_pixel().unwrap_or_else(|| d.read_pixel(0, 0));
        proc::terminate(&p, 1);
        check!(proc::wait_exit(&p, 60_000).is_some(), "a killed opcomp.exe did not end");
        check!(there && owner == Some(p.pid) && seen == 0xFF20_6040, "before the kill: a present {there}, the owner {owner:?}, a pixel {seen:#x}");
        console_is_back(&d)?;
        // The screen reads the picture until its next vertical blank, and the
        // reaper may have the program's last reference.
        let program = Arc::downgrade(&p);
        drop(p);
        check!(soon(|| program.strong_count() == 0 && !d.reads_left_pictures()), "the program or its picture is still held after round {round}");
        if round == 0 {
            free = pmm::stats().free;
        }
        let back = soon(|| pmm::stats().free + (1 << 20) > free);
        check!(back, "{} bytes stay used after round {round}", free.saturating_sub(pmm::stats().free));
    }
    answer(CHECK, true);
    Ok(())
}

/// `opcomp` alone animates the screen, and never asks for its size again.
/// Another thread changes the size four times, and each round kills the
/// program a little later in that.
fn owner_killed_in_a_change_of_the_size() -> TestResult {
    let Some(d) = display::get().filter(|d| d.screen().caps() & MODES != 0) else {
        kprintln!("  (the screen has one size: nothing to test)");
        return Ok(());
    };
    const ROUNDS: u64 = 12;
    let first = d.screen().mode();
    let mut owned = 0;
    for round in 0..ROUNDS {
        let before = d.stats().presents;
        let p = spawn("")?;
        check!(soon(|| p.has_exited() || d.stats().presents > before + 3) && !p.has_exited(), "opcomp.exe presents nothing");
        let (done, failed) = (Arc::new(Semaphore::new(0)), Arc::new(AtomicU32::new(0)));
        let (tell, count) = (done.clone(), failed.clone());
        sched::spawn("size changes", move || {
            for (width, height) in [(1920, 1080), (640, 480), (1001, 701), (800, 600)] {
                if display::set_mode(ScreenMode { width, height, refresh_mhz: 60_000 }).is_err() {
                    count.fetch_add(1, Ordering::Relaxed);
                }
            }
            tell.release();
        });
        // Four changes take some 10 to 100 ms.
        time::busy_wait_us(round * 2_500);
        owned += u32::from(d.is_owned() && d.size() != [800, 600]);
        proc::terminate(&p, 1);
        let ended = proc::wait_exit(&p, 60_000).is_some();
        done.acquire();
        let back = if ended { console_is_back(&d) } else { Err("a killed opcomp.exe did not end".into()) };
        let size = d.size();
        display::set_mode(first).map_err(|e| format!("back to the first size: {}", nt::name(e)))?;
        back.map_err(|e| format!("round {round}: {e}"))?;
        check!(size == [800, 600] && failed.load(Ordering::Relaxed) == 0, "round {round}: the screen is {size:?}, {} changes failed", failed.load(Ordering::Relaxed));
        console_is_back(&d)?;
    }
    kprintln!("  ({owned} of {ROUNDS} killed before the last change)");
    check!(owned > 0, "no program was killed in a change of the size");
    Ok(())
}
