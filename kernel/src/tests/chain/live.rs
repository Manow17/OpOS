//! Chains of windows, on the machine's own frame clock.

use super::super::gpu::rig::{Nothing, Random, aside, failed, soon};
use super::rig::{Compositor, Presenter, Stage, Window, leaves_nothing, present};
use super::{TestResult, check};
use crate::arch::cpu;
use crate::gpu::{abi, chain};
use crate::gui::wm::{WM, WS_VISIBLE};
use crate::gui::{display, paint};
use crate::ntstatus::{self as nt, NtStatus};
use crate::proc::handle::Object;
use crate::syscall::section::SectionObject;
use crate::{sched, time};
use alloc::format;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use opos_winabi::gui::{SCENE_DRAWN, SceneWindow};

fn frame() -> u64 {
    display::get().map_or(0, |d| d.current_frame())
}

/// The window has a new chain that shows its first picture.
fn first_shows(stage: &Stage, window: &Window) -> Result<Presenter, String> {
    let c = stage.chain(window)?;
    c.present(1, 0, (0, 0)).map_err(failed("PRESENT"))?;
    check!(chain::of_window(window.handle).is_some_and(|x| x.id == c.chain), "the first present does not show");
    Ok(c)
}

/// With nobody looking, presents have their turns on the frame clock and
/// pictures come back; one that is never ready stops only its own chain.
pub fn without_a_compositor() -> TestResult {
    leaves_nothing(|| {
        let stage = Stage::new()?;
        let (window, other) = (stage.window()?, stage.window()?);
        let c = stage.chain(&window)?;
        let ready = stage.fence()?;
        // Thirty pictures of two frames each, each drawn once the one that
        // had its memory has left.
        let from = frame();
        for serial in 1..=30 {
            if serial > 3 {
                soon("a picture back", || c.freed() >= serial - 3)?;
            }
            c.present(serial, 2, (ready, serial)).map_err(failed("PRESENT"))?;
            stage.signal(ready, serial)?;
        }
        c.frees(29)?;
        let took = frame() - from;
        check!(took >= 2 * 29, "30 pictures of 2 frames had their turns in {took} frames");
        // Never ready: the last picture stays, also behind it.
        c.present(31, 1, (ready, 1000)).map_err(failed("PRESENT"))?;
        c.present(32, 0, (0, 0)).map_err(failed("PRESENT"))?;
        let d = first_shows(&stage, &other)?;
        for serial in 2..=5 {
            d.present(serial, 1, (0, 0)).map_err(failed("PRESENT"))?;
        }
        d.frees(4)?;
        check!(c.freed() == 29, "a present passed one that is not ready");
        // A hidden window's too.
        if let Some(w) = WM.lock().get_mut(other.handle) {
            w.style &= !WS_VISIBLE;
        }
        d.present(6, 1, (0, 0)).map_err(failed("PRESENT"))?;
        d.frees(5)?;
        stage.signal(ready, 1000)?;
        c.frees(31)
    })
}

/// What a fifth present answers, made aside while four wait for `ready`.
fn blocked(stage: &Stage, c: &Presenter, ready: u64, then: impl FnOnce() -> TestResult) -> Result<Result<(), NtStatus>, String> {
    for serial in 1..=4 {
        c.present(serial, 0, (ready, serial)).map_err(failed("PRESENT"))?;
    }
    let answer = Arc::new(crate::sync::SpinLock::new(None));
    let (to, program, device, how) = (answer.clone(), stage.program.clone(), c.device, present(c.chain, 5, 0, (0, 0)));
    let fifth = aside(move || {
        let r = program.call::<_, Nothing>(device, abi::PRESENT, &how).map(|_| ());
        *to.lock() = Some(r);
        Ok(())
    });
    sched::sleep_ms(60);
    check!(answer.lock().is_none(), "a fifth present did not wait");
    // One that is wrong hears so at once.
    check!(c.present(4, 0, (0, 0)) == Err(nt::INVALID_PARAMETER));
    then()?;
    fifth.join()?;
    let r = answer.lock().take();
    r.ok_or_else(|| String::from("no answer"))
}

pub fn fifth_present_waits() -> TestResult {
    leaves_nothing(|| {
        // Until one of the four has its turn,
        let stage = Stage::new()?;
        let window = stage.window()?;
        let (c, ready) = (stage.chain(&window)?, stage.fence()?);
        let r = blocked(&stage, &c, ready, || stage.signal(ready, 1))?;
        check!(r.is_ok(), "{:#x?}", r);
        stage.signal(ready, 4)?;
        c.frees(4)?;
        // or the window goes,
        let c = stage.chain(&window)?;
        let ready = stage.fence()?;
        let r = blocked(&stage, &c, ready, || Ok(drop(window)))?;
        check!(r == Err(nt::INVALID_PARAMETER), "{:#x?}", r);
        c.frees(4)?;
        // or the handle is cancelled: then nothing waits on it any more.
        let window = stage.window()?;
        let c = stage.chain(&window)?;
        let ready = stage.fence()?;
        let r = blocked(&stage, &c, ready, || stage.tell(abi::CANCEL, &Nothing).map_err(failed("CANCEL")))?;
        check!(r == Err(nt::CANCELLED), "{:#x?}", r);
        check!(c.present(5, 0, (0, 0)) == Err(nt::CANCELLED));
        // Those presents never were: the four before go on, whoever waits
        // for a picture gets it once another shows, and the next is the
        // fifth.
        check!(c.freed() == 0);
        stage.signal(ready, 4)?;
        c.frees(3)?;
        c.present(5, 0, (0, 0)).map_err(failed("the present after CANCEL"))?;
        c.frees(4)?;
        Ok(())
    })
}

pub fn new_one_takes_the_place() -> TestResult {
    leaves_nothing(|| {
        let stage = Stage::new()?;
        let window = stage.window()?;
        let shows = || chain::of_window(window.handle).map_or(0, |c| c.id);
        let old = first_shows(&stage, &window)?;
        // The new one shows with its first picture, not before.
        let new = stage.chain(&window)?;
        let ready = stage.fence()?;
        new.present(1, 1, (ready, 1)).map_err(failed("PRESENT"))?;
        old.present(2, 0, (0, 0)).map_err(failed("PRESENT to the old one"))?;
        check!(shows() == old.chain && old.freed() == 1);
        stage.signal(ready, 1)?;
        soon("the new one", || shows() == new.chain)?;
        // All of the old one's pictures are free, and it is over.
        old.frees(2)?;
        soon("the old one's end", || chain::count() == 1)?;
        check!(old.present(3, 0, (0, 0)) == Err(nt::INVALID_PARAMETER));
        // One that nobody ever presented to goes when another is made.
        let unused = stage.chain(&window)?;
        let last = stage.chain(&window)?;
        check!(unused.present(1, 0, (0, 0)) == Err(nt::INVALID_PARAMETER));
        soon("the unused one's end", || chain::count() == 2)?;
        check!(new.present(2, 0, (0, 0)).is_ok() && last.present(1, 0, (0, 0)).is_ok() && shows() == last.chain);
        // A process has only so many.
        let mut all = Vec::new();
        let r = loop {
            let (mut how, memory) = stage.asks(&window)?;
            how.released = last.released;
            match stage.call::<_, abi::ChainId>(abi::CHAIN, &how) {
                Ok(id) => check!(stage.tell(abi::PRESENT, &present(id.chain, 1, 0, (ready, 2))).is_ok()),
                Err(e) => break e,
            }
            all.push(memory);
        };
        check!(r == nt::INSUFFICIENT_RESOURCES && all.len() == chain::MAX_CHAINS - 1, "{} chains, then {}", all.len(), nt::name(r));
        Ok(())
    })
}

/// The compositor's pictures are the program's again when it says so, or
/// when it is gone.
pub fn compositor_holds() -> TestResult {
    leaves_nothing(|| {
        let stage = Stage::new()?;
        let window = stage.window()?;
        let compositor = Compositor::new()?;
        check!(compositor.shown(&window)?.chain == 0, "a picture where there is no chain");
        let c = first_shows(&stage, &window)?;
        c.memory.set(512 * 3, 0x1234);
        let s = compositor.shown(&window)?;
        let (how, at) = (&c.how, s.buffer as usize);
        check!((s.chain, s.serial, at, s.count) == (c.chain, 1, 1, 0));
        check!((s.width, s.height, s.stride, s.format, s.offset) == (how.width, how.height, how.stride, how.format, how.offset[at]));
        // It may read the picture's section, not write it.
        let l = compositor.look(s.chain, s.buffer).map_err(failed("LOOK"))?;
        check!(l.size == c.memory.bytes());
        let object = compositor.0.program.process.handles.lock().get(l.handle);
        let Some(Object::Section(h)) = object else { return Err("LOOK gave no section".into()) };
        check!(h.access & 2 == 0 && h.access & 4 != 0, "access {:#x}", h.access);
        let SectionObject::Data(section) = &*h.object else { return Err("LOOK gave another section".into()) };
        check!(section.size == c.memory.bytes());
        // The program goes on; what the compositor may read stays.
        for serial in 2..=4 {
            let mut p = present(c.chain, serial, 0, (0, 0));
            (p.count, p.damage[0]) = (1, [serial as i32, 0, 64, 48]);
            c.tell(&p).map_err(failed("PRESENT"))?;
        }
        check!(c.freed() == 0, "released up to {} under the compositor", c.freed());
        check!(compositor.release(c.chain, 5) == Err(nt::INVALID_PARAMETER) && compositor.release(c.chain, 2) == Err(nt::INVALID_PARAMETER));
        let s = compositor.shown(&window)?;
        check!((s.serial, s.count) == (4, 0));
        check!(compositor.release(c.chain, 3).is_ok() && c.freed() == 3);
        let mut p = present(c.chain, 5, 0, (0, 0));
        (p.count, p.damage[0]) = (1, [1, 2, 3, 4]);
        c.tell(&p).map_err(failed("PRESENT"))?;
        let s = compositor.shown(&window)?;
        check!((s.serial, s.count, s.damage[0], s.damage[1]) == (5, 2, [4, 0, 64, 48], [1, 2, 3, 4]), "{} {} {:?}", s.serial, s.count, &s.damage[..2]);
        check!(c.freed() == 3);
        // A new chain leaves it what it has of the old one.
        let new = first_shows(&stage, &window)?;
        sched::sleep_ms(150);
        check!(c.freed() == 3 && compositor.look(c.chain, s.buffer).is_ok(), "the old one's picture was given back");
        check!(compositor.shown(&window)?.chain == new.chain);
        check!(compositor.release(c.chain, 5).is_ok());
        c.frees(5)?;
        // It dies with a picture; another starts with everything.
        new.present(2, 0, (0, 0)).map_err(failed("PRESENT"))?;
        sched::sleep_ms(150);
        check!(new.freed() == 0);
        drop(compositor);
        new.frees(1)?;
        let compositor = Compositor::new()?;
        let s = compositor.shown(&window)?;
        check!((s.serial, s.count) == (2, 0));
        // The window goes while it has the picture.
        drop(window);
        sched::sleep_ms(50);
        check!(new.freed() == 1 && chain::count() == 1);
        check!(compositor.release(new.chain, 2).is_ok());
        new.frees(2)
    })
}

/// The scene says which chain a window shows, and rises with each picture
/// of a window that is seen.
pub fn scene_tells() -> TestResult {
    leaves_nothing(|| {
        let stage = Stage::new()?;
        let window = stage.window()?;
        let entry = || -> Result<SceneWindow, String> {
            let all = WM.lock().scene(4096).map_err(|n| format!("{n} windows"))?;
            all.into_iter().find(|w| w.hwnd == window.handle).ok_or_else(|| String::from("the window is not in the scene"))
        };
        let e = entry()?;
        check!(e.chain == 0 && e.flags & SCENE_DRAWN == 0);
        let c = stage.chain(&window)?;
        check!(entry()?.chain == 0);
        let before = paint::serial();
        c.present(1, 0, (0, 0)).map_err(failed("PRESENT"))?;
        check!(paint::serial() > before);
        let e = entry()?;
        check!(e.chain == c.chain && e.flags & SCENE_DRAWN != 0);
        let before = paint::serial();
        c.present(2, 0, (0, 0)).map_err(failed("PRESENT"))?;
        check!(paint::serial() > before);
        if let Some(w) = WM.lock().get_mut(window.handle) {
            w.style &= !WS_VISIBLE;
        }
        let before = paint::serial();
        c.present(3, 0, (0, 0)).map_err(failed("PRESENT"))?;
        check!(paint::serial() == before, "a hidden window woke the compositor");
        if let Some(w) = WM.lock().get_mut(window.handle) {
            w.style |= WS_VISIBLE;
        }
        // The device goes: what GDI drew is there again, all of it.
        let _ = entry()?;
        stage.program.close(stage.device);
        soon("the chain's end", || chain::count() == 0)?;
        let e = entry()?;
        check!(e.chain == 0 && e.damage_count == 1 && e.damage[0] == [0, 0, 64, 48], "{} {} {:?}", e.chain, e.damage_count, e.damage[0]);
        Ok(())
    })
}

/// The device's end, the process's, and that of a program with everything
/// under way.
pub fn ends() -> TestResult {
    leaves_nothing(|| {
        let stage = Stage::new()?;
        let window = stage.window()?;
        let device = Stage::open(&stage.program)?;
        let kept = first_shows(&stage, &window)?;
        // Another device's chain is not this one's.
        let there = Stage { program: stage.program.clone(), device };
        let other = there.chain(&window)?;
        check!(stage.tell(abi::PRESENT, &present(other.chain, 1, 0, (0, 0))) == Err(nt::INVALID_PARAMETER));
        let never = there.fence()?;
        for serial in 1..=4 {
            other.present(serial, 1, (never, 1)).map_err(failed("PRESENT"))?;
        }
        let gone = other.released;
        stage.program.close(device);
        soon("its end", || chain::count() == 1)?;
        let value: u64 = stage.call(abi::VALUE, &abi::FencePoint { fence: gone, value: 0 }).map_err(failed("VALUE"))?;
        check!(value == 4, "released at {value}");
        check!(kept.present(2, 0, (0, 0)).is_ok());
        // The process ends with presents that wait and a compositor that
        // looks.
        let compositor = Compositor::new()?;
        let s = compositor.shown(&window)?;
        check!(s.serial == 2);
        kept.present(3, 0, (never, 1)).map_err(failed("PRESENT"))?;
        stage.program.end()?;
        check!(compositor.shown(&window)?.chain == 0);
        check!(compositor.release(s.chain, 2).is_ok());
        soon("the last chain's end", || chain::count() == 0)
    })
}

/// Programs, a compositor and windows that come and go, all at once: every
/// picture comes back and nothing stays.
pub fn all_at_once() -> TestResult {
    const LASTS_US: u64 = 1_500_000;
    leaves_nothing(|| {
        let until = cpu::rdtsc() + time::us_to_ticks(LASTS_US);
        let compositor = Compositor::new()?;
        let stage = Arc::new(Stage::new()?);
        let windows: Arc<crate::sync::SpinLock<Vec<u64>>> = Arc::new(crate::sync::SpinLock::new(alloc::vec![0; 3]));
        let programs: Vec<_> = (0..3)
            .map(|n| {
                let (stage, windows) = (stage.clone(), windows.clone());
                aside(move || {
                    let mut random = Random(0x5EED + n as u64);
                    while cpu::rdtsc() < until {
                        let window = stage.window()?;
                        windows.lock()[n] = window.handle;
                        for _ in 0..1 + random.below(3) {
                            a_program(&stage, &window, &mut random)?;
                        }
                        windows.lock()[n] = 0;
                    }
                    Ok(())
                })
            })
            .collect();
        // The compositor: looks, checks, and lets go of what it had.
        let mut has: Vec<abi::Shown> = Vec::new();
        let mut looked = 0;
        while cpu::rdtsc() < until {
            let all = windows.lock().clone();
            for handle in all.into_iter().filter(|h| *h != 0) {
                let s: abi::Shown = compositor.0.call(abi::SHOWN, &abi::AskChain { window: handle }).map_err(failed("SHOWN"))?;
                if s.chain == 0 {
                    continue;
                }
                looked += 1;
                if let Some(old) = has.iter_mut().find(|h| h.chain == s.chain) {
                    check!(s.serial >= old.serial, "chain {} went back from {} to {}", s.chain, old.serial, s.serial);
                    *old = s;
                } else {
                    has.push(s);
                }
                compositor.release(s.chain, s.serial - 1).map_err(failed("RELEASE"))?;
            }
            if has.len() > 6 {
                let old = has.remove(0);
                compositor.release(old.chain, old.serial).map_err(failed("RELEASE of the last"))?;
            }
            sched::sleep_ms(1);
        }
        drop(compositor);
        programs.into_iter().try_for_each(|p| p.join())?;
        check!(looked > 20, "the compositor saw {looked} pictures");
        Ok(())
    })
}

/// A chain's life: some pictures, some never ready, and its end by a newer
/// one or the window.
fn a_program(stage: &Stage, window: &Window, random: &mut Random) -> TestResult {
    let c = stage.chain(window)?;
    let ready = stage.fence()?;
    let last = 1 + random.below(12) as u64;
    for serial in 1..=last {
        if serial > 3 {
            soon("a picture back", || c.freed() >= serial - 3)?;
        }
        c.present(serial, random.below(2) as u32, (ready, serial)).map_err(failed("PRESENT"))?;
        if serial < last || random.below(4) != 0 {
            stage.signal(ready, serial)?;
        }
    }
    if random.below(2) == 0 {
        sched::sleep_ms(random.below(20) as u64);
    }
    Ok(())
}
