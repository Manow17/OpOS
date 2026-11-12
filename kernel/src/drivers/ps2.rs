//! PS/2 keyboard on the i8042 controller (scan code set 1, as translated by
//! the controller), US layout.

use crate::arch::port::{inb, outb};
use crate::input;
use crate::sync::SpinLock;
use core::sync::atomic::{AtomicBool, Ordering};

const DATA: u16 = 0x60;
const STATUS: u16 = 0x64;
const COMMAND: u16 = 0x64;
const STATUS_OUTPUT_FULL: u8 = 1 << 0;
const STATUS_INPUT_FULL: u8 = 1 << 1;
const STATUS_AUX_DATA: u8 = 1 << 5;

static PRESENT: AtomicBool = AtomicBool::new(false);
static STATE: SpinLock<KeyState> = SpinLock::new(KeyState::new());

#[derive(Clone, Copy, Default)]
pub struct KeyState {
    shift_left: bool,
    shift_right: bool,
    ctrl: bool,
    caps_lock: bool,
    extended: bool,
}

impl KeyState {
    pub const fn new() -> Self {
        Self { shift_left: false, shift_right: false, ctrl: false, caps_lock: false, extended: false }
    }
}

#[rustfmt::skip]
const NORMAL: [u8; 0x3A] = [
    0, 0x1B, b'1', b'2', b'3', b'4', b'5', b'6', b'7', b'8', b'9', b'0', b'-', b'=', 0x08, b'\t',
    b'q', b'w', b'e', b'r', b't', b'y', b'u', b'i', b'o', b'p', b'[', b']', b'\n', 0, b'a', b's',
    b'd', b'f', b'g', b'h', b'j', b'k', b'l', b';', b'\'', b'`', 0, b'\\', b'z', b'x', b'c', b'v',
    b'b', b'n', b'm', b',', b'.', b'/', 0, b'*', 0, b' ',
];

#[rustfmt::skip]
const SHIFTED: [u8; 0x3A] = [
    0, 0x1B, b'!', b'@', b'#', b'$', b'%', b'^', b'&', b'*', b'(', b')', b'_', b'+', 0x08, b'\t',
    b'Q', b'W', b'E', b'R', b'T', b'Y', b'U', b'I', b'O', b'P', b'{', b'}', b'\n', 0, b'A', b'S',
    b'D', b'F', b'G', b'H', b'J', b'K', b'L', b':', b'"', b'~', 0, b'|', b'Z', b'X', b'C', b'V',
    b'B', b'N', b'M', b'<', b'>', b'?', 0, b'*', 0, b' ',
];

/// Translates one scan-code byte; returns the character typed, if any.
pub fn translate(state: &mut KeyState, code: u8) -> Option<u8> {
    if code == 0xE0 {
        state.extended = true;
        return None;
    }
    let extended = core::mem::take(&mut state.extended);
    let released = code & 0x80 != 0;
    let key = code & 0x7F;
    match key {
        0x2A => state.shift_left = !released,
        0x36 => state.shift_right = !released,
        0x1D => state.ctrl = !released, // left (or right, when extended) ctrl
        0x3A if !released && !extended => state.caps_lock = !state.caps_lock,
        _ => {}
    }
    if released || extended || usize::from(key) >= NORMAL.len() {
        return None;
    }
    let shift = state.shift_left || state.shift_right;
    let mut c = if shift { SHIFTED[usize::from(key)] } else { NORMAL[usize::from(key)] };
    if c == 0 {
        return None;
    }
    if state.caps_lock && c.is_ascii_alphabetic() {
        c = if shift { c.to_ascii_lowercase() } else { c.to_ascii_uppercase() };
    }
    if state.ctrl && c.is_ascii_alphabetic() {
        c = c.to_ascii_lowercase() - b'a' + 1; // Ctrl+A = 1 ... Ctrl+Z = 26
    }
    Some(c)
}

fn wait_input_clear() -> bool {
    for _ in 0..100_000 {
        // SAFETY: i8042 status port.
        if unsafe { inb(STATUS) } & STATUS_INPUT_FULL == 0 {
            return true;
        }
        core::hint::spin_loop();
    }
    false
}

fn read_data() -> Option<u8> {
    for _ in 0..100_000 {
        // SAFETY: i8042 ports.
        unsafe {
            if inb(STATUS) & STATUS_OUTPUT_FULL != 0 {
                return Some(inb(DATA));
            }
        }
        core::hint::spin_loop();
    }
    None
}

fn command(cmd: u8) -> bool {
    // SAFETY: i8042 command port.
    wait_input_clear() && {
        unsafe { outb(COMMAND, cmd) };
        true
    }
}

fn write_data(byte: u8) -> bool {
    // SAFETY: i8042 data port.
    wait_input_clear() && {
        unsafe { outb(DATA, byte) };
        true
    }
}

/// Initialises the controller and keyboard. `has_8042` comes from the ACPI
/// FADT (None if the firmware does not say). Returns true if a keyboard
/// controller was found.
pub fn init(has_8042: Option<bool>) -> bool {
    if has_8042 == Some(false) {
        return false;
    }
    // SAFETY: reading the status port is harmless; 0xFF means nothing there.
    if unsafe { inb(STATUS) } == 0xFF {
        return false;
    }
    // Stop both devices first, so a key press cannot be mistaken for a reply
    // to one of our commands.
    if !(command(0xAD) && command(0xA7)) {
        return false;
    }
    drain();
    // Configuration: scan-code translation on, port-1 clock on, port-2 clock
    // off, both IRQs off (IRQ1 is enabled by `enable_irq` once routed).
    if !command(0x20) {
        return false;
    }
    let Some(config) = read_data() else { return false };
    let config = (config | 0x40 | 0x20) & !(0x01 | 0x02 | 0x10);
    if !(command(0x60) && write_data(config) && command(0xAE)) {
        return false;
    }
    // Enable scanning (the firmware may have turned it off); ignore the ACK.
    if write_data(0xF4) {
        let _ = read_data();
    }
    PRESENT.store(true, Ordering::Relaxed);
    true
}

fn drain() {
    for _ in 0..64 {
        // SAFETY: i8042 ports.
        unsafe {
            if inb(STATUS) & STATUS_OUTPUT_FULL == 0 {
                break;
            }
            inb(DATA);
        }
    }
}

/// Turns on IRQ1. Call after the IO-APIC pin is routed, with interrupts
/// disabled; anything that arrived meanwhile is drained so the
/// edge-triggered line is low again.
pub fn enable_irq() {
    if !present() {
        return;
    }
    if command(0xAD) {
        drain();
        if command(0x20) {
            if let Some(config) = read_data() {
                let _ = command(0x60) && write_data(config | 0x01);
            }
        }
        let _ = command(0xAE);
    }
    on_interrupt();
}

pub fn present() -> bool {
    PRESENT.load(Ordering::Relaxed)
}

pub(crate) fn on_interrupt() {
    let mut state = STATE.lock();
    // SAFETY: i8042 ports.
    while unsafe { inb(STATUS) } & STATUS_OUTPUT_FULL != 0 {
        // SAFETY: as above.
        let status = unsafe { inb(STATUS) };
        let code = unsafe { inb(DATA) };
        if status & STATUS_AUX_DATA != 0 {
            continue; // mouse byte
        }
        if let Some(c) = translate(&mut state, code) {
            input::push(c);
        }
    }
}
