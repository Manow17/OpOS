//! `gpuscenes.exe`: the test scenes on the software adapter in OpOS, against
//! the pictures WARP drew of them (Phase 8 piece 11).
//!
//! * `gpuscenes scenes <first> <every>`: from the scene `first` on, every so
//!   many;
//! * `gpuscenes plain`: a few, on a processor without AVX2 and FMA;
//! * `gpuscenes layer`: the graphics layer's own tests.
//!
//! Each answers its check in `xtask/src/gpu/waits.rs`: `OPOS-CHECKED` with
//! the check's name, or `OPOS-UNSUPPORTED` while a piece it needs is missing.
//! It ends with 1 when a picture is wrong.

#![no_std]
#![no_main]

extern crate alloc;

use alloc::string::String;
use alloc::vec::Vec;
use core::arch::x86_64::{__cpuid, __cpuid_count};
use opos_dllrt::log;
use opos_gpu::{Device, Error};
use opos_gpuscenes::{Case, cases, compare::compare, run};
use opos_winabi::gpu::KIND_SOFTWARE;

#[global_allocator]
static ALLOC: opos_dllmem::ProcessHeap = opos_dllmem::ProcessHeap;

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn ExitProcess(code: u32) -> !;
    fn GetCommandLineA() -> *const u8;
    fn QueryPerformanceCounter(ticks: *mut i64) -> i32;
    fn QueryPerformanceFrequency(a_second: *mut i64) -> i32;
}

/// Named by the prebuilt `alloc`'s cleanup code; nothing unwinds here.
#[unsafe(no_mangle)]
pub extern "C" fn __CxxFrameHandler3() -> i32 {
    1 // ExceptionContinueSearch
}

/// The references, by their scene's name.
static REFERENCES: &[(&str, &[u8])] = include!(concat!(env!("OUT_DIR"), "/references.rs"));

/// Textures, blending, depth, samples, groups with barriers, long loops.
const PLAIN: [&str; 7] = ["filters", "blend-factors", "depth-formats", "samples", "groups", "atomics", "mandelbrot"];

#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    let line = command_line();
    let mut words = line.split_ascii_whitespace().skip(1);
    let good = match words.next() {
        Some("scenes") => {
            let mut number = || words.next().and_then(|w| w.parse().ok());
            let (first, every) = (number().unwrap_or(0), number().unwrap_or(1).max(1));
            draw("11-scenes-in-opos", &cases().into_iter().skip(first).step_by(every).collect::<Vec<_>>())
        }
        Some("plain") => {
            if wide() {
                log(format_args!("gpuscenes: this processor has AVX2 or FMA"));
                false
            } else {
                let some: Vec<_> = cases().into_iter().filter(|c| PLAIN.contains(&c.name)).collect();
                if some.len() != PLAIN.len() {
                    log(format_args!("gpuscenes: only {} of {} scenes have their names", some.len(), PLAIN.len()));
                }
                draw("10-scenes-without-avx2", &some) && some.len() == PLAIN.len()
            }
        }
        Some("layer") => layer(),
        _ => {
            log(format_args!("gpuscenes: scenes <first> <every>, plain or layer"));
            false
        }
    };
    // SAFETY: a plain call.
    unsafe { ExitProcess(u32::from(!good)) }
}

fn command_line() -> String {
    // SAFETY: kernel32 keeps the line, which ends with a zero.
    let line = unsafe { core::ffi::CStr::from_ptr(GetCommandLineA().cast()) };
    String::from_utf8_lossy(line.to_bytes()).into_owned()
}

/// Whether the processor has AVX2 or FMA.
fn wide() -> bool {
    __cpuid(1).ecx & 1 << 12 != 0 || __cpuid(0).eax >= 7 && __cpuid_count(7, 0).ebx & 1 << 5 != 0
}

fn ticks() -> i64 {
    let mut t = 0;
    // SAFETY: room for one number.
    unsafe { QueryPerformanceCounter(&mut t) };
    t
}

fn device() -> Result<Device, Error> {
    let software = opos_gpu::adapters().into_iter().rfind(|a| a.kind == KIND_SOFTWARE).ok_or(Error::Unsupported)?;
    Device::open(software.id)
}

fn unsupported(check: &str) -> bool {
    log(format_args!("OPOS-UNSUPPORTED {check}"));
    true
}

fn draw(check: &str, cases: &[Case]) -> bool {
    let device = match device() {
        Ok(d) => d,
        Err(Error::Unsupported) => return unsupported(check),
        Err(e) => {
            log(format_args!("gpuscenes: the software adapter: {e:?}"));
            return false;
        }
    };
    let mut second = 0;
    // SAFETY: room for one number.
    unsafe { QueryPerformanceFrequency(&mut second) };
    let (mut wrong, mut all, mut most) = (0, 0, (0, ""));
    for case in cases {
        log(format_args!("gpuscenes: {}", case.name));
        let from = ticks();
        let got = run(&device, case);
        let us = (ticks() - from) * 1_000_000 / second.max(1);
        all += us;
        most = most.max((us, case.name));
        let want = REFERENCES.iter().find(|r| r.0 == case.name).map(|r| r.1);
        let said = match (got, want) {
            (Ok(got), Some(want)) => compare(case, &got, want).err(),
            (Err(Error::Unsupported), _) => return unsupported(check),
            (Err(e), _) => Some(alloc::format!("{e:?}")),
            (_, None) => Some(String::from("no reference")),
        };
        if let Some(said) = said {
            log(format_args!("gpuscenes: {}: {said}", case.name));
            wrong += 1;
        }
    }
    log(format_args!("OPOS-METRIC gpu_scenes scenes={} wrong={wrong} us_avg={} us_max={} slowest={}", cases.len(), all / cases.len().max(1) as i64, most.0, most.1));
    if wrong == 0 && !cases.is_empty() {
        log(format_args!("OPOS-CHECKED {check}"));
    }
    wrong == 0 && !cases.is_empty()
}

/// A test that fails panics, which ends the process.
fn layer() -> bool {
    const CHECK: &str = "4-layer-in-opos";
    if let Err(Error::Unsupported) = device() {
        return unsupported(CHECK);
    }
    let tests = opos_gpu::suite::tests();
    for (name, test) in tests {
        log(format_args!("gpuscenes: {name}"));
        test(opos_gpu::suite::system);
    }
    log(format_args!("gpuscenes: {} tests of the layer passed", tests.len()));
    log(format_args!("OPOS-CHECKED {CHECK}"));
    true
}
