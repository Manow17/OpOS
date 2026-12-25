//! `gpuload.exe`: what goes on beside a game, for the harness
//! (`xtask/src/gpu/load.rs`; Phase 9). It starts the desktop, then:
//!
//! * `hogs`: programs that only compute, two for each processor (`gpuload
//!   burn`), while `gpugame frames` counts its late pictures: with Game Mode
//!   off, then on;
//! * `hostile`: a sound (`gpuload sound`), and `gpugame hostile`, a "game"
//!   that takes all it can get. The harness opens Task Manager with the
//!   keyboard and ends it; then the sound says how often it had stopped;
//! * `settings`: Settings' page of Game Mode, which the harness uses, with a
//!   program open that can be added to the list; then `gpugame plain`, a
//!   window over the screen, for the shell's dock, until the harness has set
//!   Task Manager on it.

#![no_std]
#![no_main]

extern crate alloc;

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use gpu_chains::{sound, sys};
use opos_dllmem as _;
use opos_dllrt as _;
use opos_dllrt::log;

#[global_allocator]
static ALLOC: opos_dllmem::ProcessHeap = opos_dllmem::ProcessHeap;

/// Longest the harness takes to end the hostile game.
const ENDED_MS: u32 = 120_000;
/// Set when the sound is to end.
const QUIET: &str = "OpOS-SoundEnds";

/// The personality routine that the prebuilt `compiler_builtins` names in its
/// unwind data. Nothing here ever unwinds, so it is never called (as in the
/// compositor).
#[unsafe(no_mangle)]
pub extern "C" fn __CxxFrameHandler3() -> i32 {
    1 // ExceptionContinueSearch
}

#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    let done = match sys::arguments() {
        "burn" => sys::burn(),
        "sound" => plays(),
        "hogs" => on_the_desktop(hogs),
        "hostile" => on_the_desktop(hostile),
        "settings" => on_the_desktop(settings),
        other => Err(format!("{other:?} is nothing it does")),
    };
    if let Err(e) = &done {
        log(format_args!("gpuload: FAILED: {e}"));
    }
    sys::exit(u32::from(done.is_err()))
}

fn plays() -> Result<(), String> {
    let p = sound::play(sys::event(QUIET), || log(format_args!("gpuload: a sound plays")))?;
    log(format_args!("gpuload: the sound stopped {} times in {} buffers", p.gaps, p.buffers));
    Ok(())
}

fn started(command: &str) -> Result<usize, String> {
    sys::spawn(command).ok_or(format!("{command:?} does not start"))
}

fn ends(what: &str, process: usize, ms: u32) -> Result<(), String> {
    if sys::wait_for(process, ms) {
        return Ok(());
    }
    sys::kill(process);
    Err(format!("nobody ended {what}"))
}

/// The desktop, and `f` on it.
fn on_the_desktop(f: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
    let compositor = sys::start_desktop("opcomp desktop checks")?;
    f()?;
    sys::end_desktop(compositor)?;
    log(format_args!("gpuload: done"));
    Ok(())
}

fn hogs() -> Result<(), String> {
    let hogs: Vec<usize> = (0..2 * sys::processors()).map(|_| started("gpuload burn")).collect::<Result<_, _>>()?;
    for on in [false, true] {
        sys::set_game_mode(Some(on))?;
        ends("the game", started(if on { "gpugame frames on" } else { "gpugame frames off" })?, 60_000)?;
    }
    hogs.into_iter().for_each(sys::kill);
    sys::set_game_mode(None)
}

fn hostile() -> Result<(), String> {
    let sound = started("gpuload sound")?;
    ends("the hostile game", started("gpugame hostile")?, ENDED_MS)?;
    sys::set(sys::event(QUIET));
    ends("the sound", sound, 20_000)
}

fn settings() -> Result<(), String> {
    // (The first to come has the front; who is started from behind does not
    // take it away.)
    let page = started("settings.exe gamemode")?;
    sys::sleep(1000);
    let calculator = started("calc.exe")?;
    ends("Settings", page, ENDED_MS)?;
    sys::kill(calculator);
    ends("the window over the screen", started("gpugame plain")?, ENDED_MS)
}
