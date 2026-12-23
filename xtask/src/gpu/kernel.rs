//! The step `gpu-kernel`: the kernel's GPU tests (`PHASE8` in
//! `kernel/src/tests.rs`) with a start of their own, as the other kernel tests
//! already take half of their start's time.
//!
//! `opos.test opos.gpustep` runs only these. The screen is virtio-gpu, there
//! is a `pci-testdev` with a BAR of 8 GiB, and `opos.fakes` brings the test
//! engine. Once the driver and the model of Xe-LP's engine are merged, the
//! same tests run again over them (`opos.xe=model`, on the kernel built with
//! the feature `xe-model`).

use super::waits;
use crate::qemu::{self, Display, Machine, Qemu, Session, TestDevice};
use std::path::Path;
use std::time::Duration;

/// The check that is the second start.
const ON_THE_MODEL: &str = "20-kernel-tests-on-the-model";

/// Whether the kernel's tests run over Xe-LP's driver too.
pub fn on_the_model() -> bool {
    waits::ready(ON_THE_MODEL)
}

pub fn step(q: &Qemu, dir: &Path) -> Result<String, String> {
    crate::step("Kernel GPU tests in QEMU (virtio-gpu, a device with 8 GiB of memory space, the test engine)");
    let mut report = String::new();
    let mut lines = start(q, dir, "opos.iso", "gpu-kernel", "", &mut report)?;
    if on_the_model() {
        crate::step("Kernel GPU tests in QEMU over Xe-LP's driver and the model of its engine");
        lines.extend(start(q, dir, "opos-xe-model.iso", "gpu-kernel-xe", " opos.xe=model", &mut report)?);
        lines.push(waits::checked(ON_THE_MODEL));
    }
    // A few tests chosen by hand say nothing of the others.
    if crate::ktest_only().is_none() {
        waits::verdict("gpu-kernel", &lines)?;
    }
    Ok(report)
}

/// One start of `build/<iso>`; its serial lines, left in `<name>-serial.log`.
fn start(q: &Qemu, dir: &Path, iso: &str, name: &str, words: &str, report: &mut String) -> Result<Vec<String>, String> {
    let only = crate::ktest_only();
    let port = qemu::free_port()?;
    let mut cmd = q.command(&Machine {
        iso: Some(dir.join(iso)),
        cmdline: Some(format!("opos.test opos.gpustep opos.fakes opos.inject{words}{}", only.as_ref().map_or(String::new(), |o| format!(" opos.only={o}")))),
        debug_exit: true,
        qmp_port: Some(port),
        vars: dir.join(format!("{name}-vars.fd")),
        testdev: Some(TestDevice { membar_gb: 8, backed: false }),
        ..Machine::default()
    })?;
    cmd.args(qemu::usb_args_on(Display::VirtioGpu));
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
