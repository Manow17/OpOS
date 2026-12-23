//! QEMU firmware configuration device (fw_cfg), used to pass a kernel
//! command line to test runs without changing the boot image.
//!
//! Only probed when the ACPI tables or CPUID say we run under QEMU or
//! another hypervisor, so real machines never see writes to port 0x510.

use crate::arch::cpu;
use crate::arch::port::{inb, outw};
use crate::sync::RacyCell;

const SELECTOR: u16 = 0x510;
const DATA: u16 = 0x511;
const KEY_SIGNATURE: u16 = 0x0000;
const KEY_FILE_DIR: u16 = 0x0019;

pub const CMDLINE_FILE: &str = "opt/opos/cmdline";
const CMDLINE_MAX: usize = 512;

static PRESENT: RacyCell<bool> = RacyCell::new(false);
static CMDLINE: RacyCell<([u8; CMDLINE_MAX], usize)> = RacyCell::new(([0; CMDLINE_MAX], 0));

fn read_bytes(buf: &mut [u8]) {
    for b in buf {
        // SAFETY: fw_cfg data port (presence checked by the caller).
        *b = unsafe { inb(DATA) };
    }
}

fn select(key: u16) {
    // SAFETY: fw_cfg selector port (presence checked by the caller).
    unsafe { outw(SELECTOR, key) };
}

/// Detects fw_cfg and reads the command line. Call once after ACPI init.
pub fn init() {
    if !(crate::acpi::is_qemu() || cpu::features().hypervisor) {
        return;
    }
    select(KEY_SIGNATURE);
    let mut sig = [0u8; 4];
    read_bytes(&mut sig);
    if &sig != b"QEMU" {
        return;
    }
    // SAFETY: single-threaded boot.
    unsafe { *PRESENT.get() = true };
    let mut buf = [0u8; CMDLINE_MAX];
    if let Some(n) = read_file(CMDLINE_FILE, &mut buf) {
        let text = &buf[..n];
        let end = text.iter().position(|&b| b == 0).unwrap_or(n);
        // SAFETY: single-threaded boot.
        unsafe { *CMDLINE.get() = (buf, end) };
    }
}

pub fn present() -> bool {
    // SAFETY: written once during boot.
    unsafe { *PRESENT.get() }
}

/// Reads fw_cfg file `name` into `buf`; returns the number of bytes read.
pub fn read_file(name: &str, buf: &mut [u8]) -> Option<usize> {
    select(KEY_FILE_DIR);
    let mut word = [0u8; 4];
    read_bytes(&mut word);
    let count = u32::from_be_bytes(word);
    for _ in 0..count.min(4096) {
        let mut entry = [0u8; 64];
        read_bytes(&mut entry);
        let size = u32::from_be_bytes(entry[0..4].try_into().unwrap()) as usize;
        let key = u16::from_be_bytes([entry[4], entry[5]]);
        let raw = &entry[8..64];
        let len = raw.iter().position(|&b| b == 0).unwrap_or(raw.len());
        if &raw[..len] == name.as_bytes() {
            select(key);
            let n = size.min(buf.len());
            read_bytes(&mut buf[..n]);
            return Some(n);
        }
    }
    None
}

/// The command line passed through fw_cfg (empty if none).
pub fn cmdline() -> &'static str {
    // SAFETY: written once during boot.
    let (buf, len) = unsafe { &*CMDLINE.get() };
    core::str::from_utf8(&buf[..*len]).unwrap_or("").trim()
}

/// True if `flag` appears as a whitespace-separated word on the command line.
pub fn has_flag(flag: &str) -> bool {
    cmdline().split_whitespace().any(|w| w == flag)
}

/// Whether the test harness runs this machine: the kernel's own tests
/// (`opos.test`), or programs' tests (`opos.testing`, which starts the shell
/// as usual). Devices then take what only a test may do (controllers a
/// program injects, a program as the audio mixer).
pub fn testing() -> bool {
    has_flag("opos.test") || has_flag("opos.testing")
}

/// The value of `key=value` on the command line.
pub fn value(key: &str) -> Option<&'static str> {
    cmdline().split_whitespace().find_map(|w| w.strip_prefix(key)?.strip_prefix('='))
}
