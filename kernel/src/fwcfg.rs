//! The kernel's command line. QEMU's firmware configuration device (fw_cfg)
//! passes one to test runs without changing the boot image; behind it come
//! the words of `\OPOS\CMDLINE.TXT` on the boot volume.
//!
//! fw_cfg is only probed when the ACPI tables or CPUID say we run under QEMU or
//! another hypervisor, so real machines never see writes to port 0x510.

use crate::arch::cpu;
use crate::arch::port::{inb, outw};
use crate::sync::RacyCell;

const SELECTOR: u16 = 0x510;
const DATA: u16 = 0x511;
const KEY_SIGNATURE: u16 = 0x0000;
const KEY_FILE_DIR: u16 = 0x0019;

pub const CMDLINE_FILE: &str = "opt/opos/cmdline";
/// More than the longest list of tests anybody gives.
const CMDLINE_MAX: usize = 8192;

static PRESENT: RacyCell<bool> = RacyCell::new(false);
/// Room for both, so that the file's words always fit.
const ROOM: usize = CMDLINE_MAX + 1 + opos_bootinfo::WORDS_MAX;
static CMDLINE: RacyCell<([u8; ROOM], usize)> = RacyCell::new(([0; ROOM], 0));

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

/// Puts the command line together. Call once after ACPI init.
pub fn init() {
    read_qemu();
    let file = crate::boot::data().cmdline().as_bytes();
    // SAFETY: single-threaded boot.
    let (buf, end) = unsafe { &mut *CMDLINE.get() };
    // The first of two values counts: a test's words come before the file's.
    if !file.is_empty() {
        buf[*end] = b' ';
        buf[*end + 1..][..file.len()].copy_from_slice(file);
        *end += 1 + file.len();
    }
}

/// Detects fw_cfg and reads its command line.
fn read_qemu() {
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
    // SAFETY: single-threaded boot.
    let (buf, end) = unsafe { &mut *CMDLINE.get() };
    if let Some(size) = read_file(CMDLINE_FILE, &mut buf[..CMDLINE_MAX]) {
        let text = &buf[..size.min(CMDLINE_MAX)];
        *end = text.iter().position(|&b| b == 0).unwrap_or(text.len());
        if size > CMDLINE_MAX {
            // Whole words only: half a flag may be another one.
            *end = text.iter().rposition(u8::is_ascii_whitespace).unwrap_or(0);
            kwarn!("the command line has {size} bytes; what is behind the first {end} is ignored");
        }
    }
}

pub fn present() -> bool {
    // SAFETY: written once during boot.
    unsafe { *PRESENT.get() }
}

/// Reads fw_cfg file `name` into `buf`, as much as fits; returns its size.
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
            return Some(size);
        }
    }
    None
}

/// The command line (empty if none).
pub fn cmdline() -> &'static str {
    // SAFETY: written once during boot.
    let (buf, len) = unsafe { &*CMDLINE.get() };
    core::str::from_utf8(&buf[..*len]).unwrap_or("").trim()
}

/// True if `flag` appears as a whitespace-separated word on the command line.
pub fn has_flag(flag: &str) -> bool {
    cmdline().split_whitespace().any(|w| w == flag)
}

/// `opos.fakes`, which the test harness gives: devices then take what only a
/// test may do (controllers a program injects, a program as the audio mixer).
pub fn fakes() -> bool {
    has_flag("opos.fakes")
}

/// The value of `key=value` on the command line.
pub fn value(key: &str) -> Option<&'static str> {
    cmdline().split_whitespace().find_map(|w| w.strip_prefix(key)?.strip_prefix('='))
}
