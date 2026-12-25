//! Pictures of chains that the screen shows itself (SCAN).

use super::super::display::{Flipper, on_a_flipper};
use super::super::gpu::rig::{failed, soon};
use super::rig::{Compositor, Stage, leaves_nothing, present};
use super::{TestResult, check};
use crate::arch::cpu;
use crate::gpu::{abi, chain};
use crate::gui::display;
use crate::ntstatus as nt;
use opos_winabi::plain::Plain;

const RED: u32 = 0xFFC0_2010;
const BLUE: u32 = 0xFF10_20C0;
const GREEN: u32 = 0xFF10_C020;

/// On the machine's screen: what is said to have changed is seen, what may
/// not go there is refused, and a picture is the program's again once it was
/// copied or the next one shows.
pub fn copied() -> TestResult {
    leaves_nothing(|| {
        let Some(d) = display::get() else {
            kprintln!("  (no display: nothing to test)");
            return Ok(());
        };
        let _owner = d.acquire().map_err(failed("owning the display"))?;
        let (stage, compositor) = (Stage::new()?, Compositor::new()?);
        let window = stage.window()?;
        let c = stage.large(&window, d.size())?;
        let shows = |x: u32, y: u32, color: u32| (d.read_pixel(x, y) ^ color) & 0xFF_FFFF == 0;
        c.paint(1, RED);
        c.present(1, 0, (0, 0)).map_err(failed("PRESENT"))?;
        let mut never = abi::Shown::zeroed();
        (never.chain, never.serial, never.buffer) = (c.chain, 1, 1);
        check!(compositor.scan(&never, &[]) == Err(nt::INVALID_PARAMETER), "a picture nobody was told of");
        let s = compositor.shown(&window)?;
        // Numbers that are not this picture's, and a program that has not
        // the display.
        for (chain, serial, buffer) in [(c.chain, 2, 1), (c.chain, 0, 1), (c.chain, 1, 2), (c.chain, 1, 3), (c.chain, 1, u32::MAX), (c.chain + 1000, 1, 1)] {
            check!(compositor.scan(&abi::Shown { chain, serial, buffer, ..s }, &[]) == Err(nt::INVALID_PARAMETER), "chain {chain}, serial {serial}, buffer {buffer}");
        }
        let mut how = abi::Scan::zeroed();
        (how.chain, how.buffer, how.serial, how.count) = (s.chain, s.buffer, s.serial, 17);
        check!(compositor.0.tell(abi::SCAN, &how) == Err(nt::INVALID_PARAMETER));
        (how.count, how.reserved) = (0, 1);
        check!(compositor.0.tell(abi::SCAN, &how) == Err(nt::INVALID_PARAMETER));
        how.reserved = 0;
        check!(stage.tell(abi::SCAN, &how) == Err(nt::ACCESS_DENIED));
        compositor.scan(&s, &[]).map_err(failed("SCAN"))?;
        soon("the first picture", || shows(0, 0, RED) && shows(200, 200, RED))?;
        // Of the next one only what is said to have changed is copied.
        c.paint(2, BLUE);
        let mut p = present(c.chain, 2, 0, (0, 0));
        (p.count, p.damage[0]) = (1, [100, 100, 300, 300]);
        c.tell(&p).map_err(failed("PRESENT"))?;
        let s = compositor.shown(&window)?;
        check!((s.serial, s.count) == (2, 0));
        compositor.release(c.chain, 1).map_err(failed("RELEASE"))?;
        c.frees(1)?;
        compositor.scan(&s, &[[100, 100, 300, 300]]).map_err(failed("SCAN"))?;
        soon("what changed", || shows(200, 200, BLUE))?;
        check!(shows(0, 0, RED) || d.screen().caps() & crate::gui::screen::FLIP != 0, "more was copied than changed");
        // One the program keeps from the screen, and the one after it.
        let mut p = present(c.chain, 3, 0, (0, 0));
        p.flags = abi::PRESENT_NO_FLIP;
        c.tell(&p).map_err(failed("PRESENT"))?;
        let s = compositor.shown(&window)?;
        check!(compositor.scan(&s, &[]) == Err(nt::INVALID_PARAMETER), "a picture that may not go to the screen went");
        compositor.release(c.chain, 2).map_err(failed("RELEASE"))?;
        c.frees(2)?;
        // A chain of another size, and one whose memory is not for screens.
        let (small, plain) = (stage.window()?, stage.window()?);
        let [w, h] = d.size();
        for (window, c) in [(&small, stage.large(&small, [w, h - 1])?), (&plain, stage.chain(&plain)?)] {
            c.present(1, 0, (0, 0)).map_err(failed("PRESENT"))?;
            let s = compositor.shown(window)?;
            check!(compositor.scan(&s, &[]).is_err(), "{}x{} went to a screen of {w}x{h}", s.width, s.height);
        }
        Ok(())
    })
}

/// On a screen that flips: a picture stays the screen's, whatever the
/// compositor and the program do, until the blank after the next one.
pub fn flipped() -> TestResult {
    leaves_nothing(|| on_a_flipper(on_the_flipper))
}

fn on_the_flipper(d: &display::Display, screen: &Flipper) -> TestResult {
    let owner = d.acquire().map_err(failed("owning the display"))?;
    let (stage, compositor) = (Stage::new()?, Compositor::new()?);
    let window = stage.window()?;
    let c = stage.large(&window, d.size())?;
    let page = |serial: u64| c.memory.frames()[(c.how.offset[(serial % 3) as usize] / 4096) as usize];
    let next = |serial: u64| -> TestResult {
        c.paint(serial, [GREEN, RED, BLUE][(serial % 3) as usize]);
        c.present(serial, 0, (0, 0)).map_err(failed("PRESENT"))?;
        let s = compositor.shown(&window)?;
        check!(s.serial == serial);
        if serial > 1 {
            compositor.release(c.chain, serial - 1).map_err(failed("RELEASE"))?;
        }
        compositor.scan(&s, &[]).map_err(failed("SCAN"))?;
        soon("a flip", || screen.flips().next == Some(page(serial)))
    };
    next(1)?;
    screen.blank(cpu::rdtsc());
    for serial in 2..=6 {
        next(serial)?;
        crate::sched::sleep_ms(5);
        check!(c.freed() == serial - 2, "up to {} is free while the screen shows {}", c.freed(), serial - 1);
        screen.blank(cpu::rdtsc());
        c.frees(serial - 1)?;
    }
    // The same one again, as after a frame that was composed.
    let s = compositor.shown(&window)?;
    compositor.scan(&s, &[]).map_err(failed("SCAN"))?;
    soon("the same flip", || screen.flips().next == Some(page(6)))?;
    screen.blank(cpu::rdtsc());
    // The window goes, and the compositor lets go: the chain stays for the
    // screen, until that shows its canvas.
    drop(window);
    compositor.release(c.chain, 6).map_err(failed("RELEASE"))?;
    crate::sched::sleep_ms(20);
    check!(chain::count() == 1 && c.freed() == 5, "{} chains, and up to {} is free", chain::count(), c.freed());
    drop(owner);
    screen.blank(cpu::rdtsc());
    c.frees(6)?;
    soon("the chain's end", || chain::count() == 0)
}
