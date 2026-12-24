//! The step `gpu-kernel`: the kernel's GPU tests (`PHASE8` in
//! `kernel/src/tests.rs`) with a start of their own, as the other kernel tests
//! already take half of their start's time.
//!
//! `opos.test opos.gpustep` runs only these. The screen is virtio-gpu, there
//! is a `pci-testdev` with a BAR of 8 GiB, and `opos.fakes` brings the test
//! engine. One test runs again with memory behind that BAR, where the host
//! has 12 GB to spare. Once the driver and the model of Xe-LP's engine are merged, the
//! same tests run again over them (`opos.xe=model`, on the kernel built with
//! the feature `xe-model`), and that start's screen is the firmware's
//! framebuffer: so the display's tests see both kinds.

use super::waits;
use crate::qemu::{self, Display, Machine, Qemu, Session, TestDevice};
use std::path::Path;
use std::time::Duration;

/// The check that is the second start.
const ON_THE_MODEL: &str = "20-kernel-tests-on-the-model";

/// The test that writes and reads a large BAR, and the host's free memory it
/// asks for: the BAR's 8 GiB, the machine's own and some to spare.
const LARGE_BAR: &str = "devmem_large_bar_is_mapped";
const LARGE_BAR_NEEDS: u64 = 12 << 30;

/// Whether the kernel's tests run over Xe-LP's driver too.
pub fn on_the_model() -> bool {
    waits::ready(ON_THE_MODEL)
}

pub fn step(q: &Qemu, dir: &Path) -> Result<String, String> {
    crate::step("Kernel GPU tests in QEMU (virtio-gpu, a device with 8 GiB of memory space, the test engine)");
    let mut report = String::new();
    let only = crate::ktest_only();
    let mut lines = start(q, dir, "opos.iso", "gpu-kernel", "", Display::VirtioGpu, only.as_deref(), false, &mut report)?;
    if on_the_model() {
        crate::step("Kernel GPU tests in QEMU over Xe-LP's driver and the model of its engine");
        lines.extend(start(q, dir, "opos-xe-model.iso", "gpu-kernel-xe", " opos.xe=model", Display::Vga, only.as_deref(), false, &mut report)?);
        lines.push(waits::checked(ON_THE_MODEL));
    }
    if only.as_ref().is_none_or(|o| o.split('+').any(|t| t == LARGE_BAR)) {
        let free = free_memory();
        if free >= LARGE_BAR_NEEDS {
            crate::step("A BAR of 8 GiB written and read in QEMU");
            start(q, dir, "opos.iso", "gpu-kernel-membar", " opos.membar", Display::VirtioGpu, Some(LARGE_BAR), true, &mut report)?;
        } else {
            report.push_str(&format!("  NOT COMPARED: a BAR of 8 GiB written and read (needs 12 GiB of free memory, {:.1} are)\n", free as f64 / (1u64 << 30) as f64));
        }
    }
    // A few tests chosen by hand say nothing of the others.
    if only.is_none() {
        waits::verdict("gpu-kernel", &lines)?;
    }
    Ok(report)
}

/// The host's free physical memory in bytes.
fn free_memory() -> u64 {
    /// MEMORYSTATUSEX.
    #[repr(C)]
    #[derive(Default)]
    struct MemoryStatus {
        length: u32,
        load: u32,
        total: u64,
        free: u64,
        rest: [u64; 5],
    }
    unsafe extern "system" {
        fn GlobalMemoryStatusEx(status: *mut MemoryStatus) -> i32;
    }
    let mut status = MemoryStatus { length: size_of::<MemoryStatus>() as u32, ..Default::default() };
    // SAFETY: a structure of the size it names.
    if unsafe { GlobalMemoryStatusEx(&mut status) } == 0 { 0 } else { status.free }
}

/// One start of `build/<iso>` with this screen, of all tests or `only` some,
/// with or without memory behind the large BAR; its serial lines, left in
/// `<name>-serial.log`.
#[allow(clippy::too_many_arguments)]
fn start(q: &Qemu, dir: &Path, iso: &str, name: &str, words: &str, screen: Display, only: Option<&str>, backed: bool, report: &mut String) -> Result<Vec<String>, String> {
    let port = qemu::free_port()?;
    let mut cmd = q.command(&Machine {
        iso: Some(dir.join(iso)),
        cmdline: Some(format!("opos.test opos.gpustep opos.fakes opos.inject{words}{}", only.map_or(String::new(), |o| format!(" opos.only={o}")))),
        debug_exit: true,
        qmp_port: Some(port),
        vars: dir.join(format!("{name}-vars.fd")),
        testdev: Some(TestDevice { membar_gb: 8, backed }),
        ..Machine::default()
    })?;
    cmd.args(qemu::usb_args_on(screen));
    // A device that raises its interrupt when it is told to.
    cmd.args(["-device", "edu"]);
    let mut s = Session::start(cmd, None, true)?;
    let mut problems = Vec::new();
    let (result, ..) = crate::serve_guest_tests(&mut s, port, &mut [], None, Duration::from_secs(300), &mut problems);
    let code = s.wait_exit(Duration::from_secs(15)).and_then(|s| s.code());
    let (lines, stderr) = s.finish();
    let log = dir.join(format!("{name}-serial.log"));
    crate::write(&log, lines.join("\n").as_bytes())?;
    let count = |key| result.as_ref().and_then(|r| crate::parse_kv(r, key));
    let (pass, fail) = (count("pass"), count("fail"));
    // There may be no test yet, but one asked for by name must run.
    let missing = only.is_some() && pass == Some(0);
    if fail != Some(0) || missing || code != Some(33) || !problems.is_empty() {
        return Err(format!(
            "kernel GPU tests ({name}) failed: pass={pass:?} fail={fail:?}, QEMU exit code {code:?} (expected 33) (log: {}) {} {}",
            log.display(),
            problems.join("; "),
            stderr.trim()
        ));
    }
    report.push_str(&format!("kernel GPU tests ({name}): {} passed, 0 failed\n", pass.unwrap_or(0)));
    for l in &lines {
        if let Some((_, metric)) = l.split_once("OPOS-METRIC ") {
            report.push_str(&format!("  {metric}\n"));
        }
    }
    Ok(lines)
}
