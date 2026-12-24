//! `gpudesk.exe`: the desktop with programs that draw, for the harness
//! (`xtask/src/gpu/apps.rs`). It has the compositor check every picture it
//! reads, and takes orders, a line each, on its console:
//!
//! * `start <command line>`: starts a program;
//! * `key <class> <number>`: a key pressed in the window of that class;
//! * `cursor <x> <y>`: puts the mouse there;
//! * `close <class>`: closes it as its user would;
//! * `ended <program>`: waits for the program to end, and tells how it did;
//! * `figures`: what the kernel tells of all the GPUs;
//! * `churn <seconds>`: opens, moves, minimizes, restores and closes windows,
//!   so that the desktop animates all the time;
//! * `load <percent> <seconds>`: keeps the test engine (`opos.fakes`) busy;
//! * `end`: ends the desktop.
//!
//! Each is answered with `gpudesk: did <order>`, or `gpudesk: FAILED: ...`.

#![no_std]
#![no_main]

extern crate alloc;

mod base;
#[path = "../../../../../desktop/taskmgr/src/figures.rs"]
mod figures;

use alloc::string::String;
use alloc::vec::Vec;
use base::*;
use core::ptr;
use opos_gpu::backend::Point;
use opos_winabi::gpu::{KIND_TEST, QUEUE_COMPUTE, QUEUE_COPY, QUEUE_GRAPHICS};

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CreateEventW(attributes: usize, manual: i32, initial: i32, name: *const u16) -> usize;
    fn CreateProcessW(app: usize, cmd: *mut u16, pa: usize, ta: usize, inherit: i32, flags: u32, env: usize, dir: usize, si: *mut [u64; 13], pi: *mut [usize; 3]) -> i32;
    fn WaitForSingleObject(h: usize, ms: u32) -> u32;
    fn GetExitCodeProcess(h: usize, code: *mut u32) -> i32;
    fn GetStdHandle(which: u32) -> usize;
    fn ReadFile(h: usize, buf: *mut u8, len: u32, read: *mut u32, overlapped: usize) -> i32;
}

#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "system" {
    fn FindWindowW(class: *const u16, name: *const u16) -> usize;
    fn PostMessageW(h: usize, m: u32, wp: usize, lp: isize) -> i32;
    fn SetCursorPos(x: i32, y: i32) -> i32;
    fn ShowWindowAsync(h: usize, cmd: i32) -> i32;
    fn SetWindowPos(h: usize, after: usize, x: i32, y: i32, cx: i32, cy: i32, flags: u32) -> i32;
}

const STD_INPUT: u32 = -10i32 as u32;
const WM_CLOSE: u32 = 0x10;
const WM_KEYDOWN: u32 = 0x100;
const SW_MINIMIZE: i32 = 6;
const SW_RESTORE: i32 = 9;
const SWP_NOSIZE_NOZORDER_NOACTIVATE_ASYNC: u32 = 0x4015;

/// How long a program has to open or close its window, or to end.
const PATIENCE_MS: u64 = 60_000;
/// The desktop's animations are shorter than this.
const ANIMATED_MS: u32 = 400;
/// What `churn` opens: the program, and its window's class.
const VISITORS: [(&str, &str); 2] = [("notepad", "Notepad"), ("calc", "OpOS Calculator")];

type Done = Result<(), String>;

#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    let done = desktop();
    if let Err(e) = &done {
        log(format_args!("gpudesk: FAILED: {e}"));
    }
    exit(u32::from(done.is_err()))
}

fn desktop() -> Done {
    // SAFETY: a terminated name. (Set, and there until this program ends.)
    unsafe { CreateEventW(0, 1, 1, wide("OpOS-ChainCheck").as_ptr()) };
    let mut started = alloc::vec![(String::from("opcomp"), spawn("opcomp desktop")?)];
    window("OpShell")?;
    log(format_args!("gpudesk: ready"));
    loop {
        let order = line();
        let (what, rest) = order.split_once(' ').unwrap_or((&order, ""));
        match what {
            "start" => started.push((rest.split(' ').next().unwrap_or("").into(), spawn(rest)?)),
            "key" => {
                let (class, key) = rest.split_once(' ').unwrap_or((rest, ""));
                post(window(class)?, WM_KEYDOWN, number(key)?);
            }
            "cursor" => {
                let [x, y] = two(rest)?;
                // SAFETY: a plain call.
                unsafe { SetCursorPos(x as i32, y as i32) };
            }
            "close" => post(window(rest)?, WM_CLOSE, 0),
            "ended" => ended(&mut started, rest)?,
            "figures" => told(),
            "churn" => churn(number(rest)? as u64)?,
            "load" => {
                let [percent, seconds] = two(rest)?;
                load(percent as u64, seconds as u64)?;
            }
            "end" => {
                spawn("opshell exit")?;
                ended(&mut started, "opcomp")?;
                log(format_args!("gpudesk: did end"));
                return Ok(());
            }
            _ => return Err(alloc::format!("no such order: {order:?}")),
        }
        log(format_args!("gpudesk: did {order}"));
    }
}

/// The next order.
fn line() -> String {
    let (mut all, mut n) = ([0; 256], 0);
    // SAFETY: a buffer of that length.
    unsafe { ReadFile(GetStdHandle(STD_INPUT), all.as_mut_ptr(), all.len() as u32, &mut n, 0) };
    String::from_utf8_lossy(&all[..n as usize]).trim().into()
}

fn number(text: &str) -> Result<usize, String> {
    text.parse().map_err(|_| alloc::format!("{text:?} is no number"))
}

fn two(text: &str) -> Result<[usize; 2], String> {
    let (a, b) = text.split_once(' ').unwrap_or((text, ""));
    Ok([number(a)?, number(b)?])
}

/// Starts a program; its process.
fn spawn(command: &str) -> Result<usize, String> {
    let mut line = wide(command);
    let (mut si, mut pi) = ([0u64; 13], [0usize; 3]);
    si[0] = 104; // STARTUPINFOW's size
    // SAFETY: a terminated command line, which may be written, and our
    // structures.
    let ok = unsafe { CreateProcessW(0, line.as_mut_ptr(), 0, 0, 0, 0, 0, 0, &mut si, &mut pi) };
    if ok != 0 { Ok(pi[0]) } else { Err(alloc::format!("{command} does not start")) }
}

fn ended(started: &mut Vec<(String, usize)>, name: &str) -> Done {
    let i = started.iter().position(|s| s.0 == name).ok_or_else(|| alloc::format!("{name} was not started"))?;
    let (process, mut code) = (started.remove(i).1, 0);
    // SAFETY: our process handle, and a valid out pointer.
    unsafe {
        if WaitForSingleObject(process, PATIENCE_MS as u32) != 0 {
            return Err(alloc::format!("{name} does not end"));
        }
        GetExitCodeProcess(process, &mut code);
    }
    log(format_args!("gpudesk: {name} ended with {code}"));
    Ok(())
}

fn find(class: &str) -> usize {
    // SAFETY: a terminated class name.
    unsafe { FindWindowW(wide(class).as_ptr(), ptr::null()) }
}

/// Waits until `ready`; an error if it never is.
fn until(what: &str, ready: impl Fn() -> bool) -> Done {
    let end = ms() + PATIENCE_MS;
    while !ready() {
        if ms() > end {
            return Err(alloc::format!("{what}: it takes too long"));
        }
        sleep(20);
    }
    Ok(())
}

/// The window of that class, once there is one.
fn window(class: &str) -> Result<usize, String> {
    until(class, || find(class) != 0)?;
    Ok(find(class))
}

fn post(window: usize, message: u32, wp: usize) {
    // SAFETY: a plain call.
    unsafe { PostMessageW(window, message, wp, 0) };
}

fn told() {
    let Some(gpus) = figures::Gpus::open() else { return };
    for a in gpus.adapters() {
        let f = gpus.figures(a.id, 0);
        log(format_args!("gpudesk: adapter={} kind={} memory={} busy={} jobs={} resets={}", a.id, a.kind, f.memory, f.busy.iter().sum::<u64>(), f.jobs, f.resets));
    }
}

fn churn(seconds: u64) -> Done {
    let end = ms() + seconds * 1000;
    let mut rounds = 0;
    while ms() < end {
        let (program, class) = VISITORS[rounds % VISITORS.len()];
        spawn(program)?;
        let w = window(class)?;
        sleep(ANIMATED_MS);
        for i in 0..8 {
            // SAFETY: a plain call.
            unsafe { SetWindowPos(w, 0, 60 + 70 * i, 80 + 30 * (i % 4), 0, 0, SWP_NOSIZE_NOZORDER_NOACTIVATE_ASYNC) };
            sleep(40);
        }
        for command in [SW_MINIMIZE, SW_RESTORE] {
            // SAFETY: a plain call.
            unsafe { ShowWindowAsync(w, command) };
            sleep(ANIMATED_MS);
        }
        post(w, WM_CLOSE, 0);
        until(class, || find(class) == 0)?;
        sleep(ANIMATED_MS / 2);
        rounds += 1;
    }
    log(format_args!("gpudesk: churn rounds={rounds}"));
    Ok(())
}

/// Has the test engine's graphics work for `percent` of the time, its
/// compute half as much and its copies a quarter.
fn load(percent: u64, seconds: u64) -> Done {
    const TURN_US: u64 = 50_000;
    const SPIN: u64 = 6;
    const AT: u64 = 0x10_0000;
    const PAGE: u64 = 4096;
    let said = |e| alloc::format!("the test engine: {e:?}");
    let adapter = opos_gpu::adapters().into_iter().find(|a| a.kind == KIND_TEST).ok_or("there is no test engine")?;
    let (gpu, _) = opos_gpu::kernel::open(adapter.id).map_err(said)?;
    let kinds = [QUEUE_GRAPHICS, QUEUE_COMPUTE, QUEUE_COPY];
    let memory = gpu.memory(PAGE, 0).map_err(said)?;
    let mut queues = Vec::new();
    for (i, kind) in kinds.into_iter().enumerate() {
        // SAFETY: a command of four words, in memory of a page.
        unsafe { memory.cpu.add(32 * i).cast::<[u64; 4]>().write([SPIN, (TURN_US * percent / 100) >> i, 0, 0]) };
        queues.push(gpu.queue(kind).map_err(said)?);
    }
    gpu.bind(&memory, AT, 0).map_err(said)?;
    let fence = gpu.fence(0).map_err(said)?;
    let start = ms();
    for turn in 1.. {
        let now = ms() - start;
        if now > seconds * 1000 {
            break;
        }
        // One at a time, each when its turn has come.
        sleep((turn * TURN_US / 1000).saturating_sub(now) as u32);
        for (i, queue) in queues.iter().enumerate() {
            let point = Point { fence, value: turn };
            let signal: &[Point] = if i == 0 { &[point] } else { &[] };
            gpu.submit(*queue, AT + 32 * i as u64, 32, &[], signal).map_err(said)?;
        }
        gpu.wait(&[Point { fence, value: turn }], true, -1).map_err(said)?;
    }
    Ok(())
}
