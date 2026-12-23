//! The i8042 PS/2 controller: the keyboard (scan code set 1, as the
//! controller translates it) and the mouse on its auxiliary port (IRQ 12),
//! with the IntelliMouse extensions: a wheel (device ID 3, four-byte
//! packets) and the fourth and fifth buttons (ID 4).
//!
//! Every key and every mouse packet becomes an event of the raw input
//! queue (`gui::input`): keys as make and break codes with their E0/E1
//! prefixes, packets as relative motion (positive down, as the screen
//! counts), button transitions and wheel turns. Keys also become
//! characters (US layout) for the kernel shell's input stream, except while
//! a compositor owns the display: then it reads them from the raw input
//! queue, and the shell gets the keyboard back with the screen.

use crate::arch::cpu;
use crate::arch::port::{inb, outb};
use crate::sync::SpinLock;
use crate::{gui, input, time};
use core::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use opos_winabi::gui as abi;

const DATA: u16 = 0x60;
const STATUS: u16 = 0x64;
const COMMAND: u16 = 0x64;
const STATUS_OUTPUT_FULL: u8 = 1 << 0;
const STATUS_INPUT_FULL: u8 = 1 << 1;
const STATUS_AUX_DATA: u8 = 1 << 5;

/// Controller configuration bits.
const CONFIG_KEYBOARD_IRQ: u8 = 0x01;
const CONFIG_AUX_IRQ: u8 = 0x02;
const CONFIG_KEYBOARD_CLOCK_OFF: u8 = 0x10;
const CONFIG_AUX_CLOCK_OFF: u8 = 0x20;
const CONFIG_TRANSLATE: u8 = 0x40;

/// Device replies.
const ACK: u8 = 0xFA;
const RESEND: u8 = 0xFE;
const SELF_TEST_PASSED: u8 = 0xAA;

/// No mouse (stored in MOUSE_ID).
const NO_MOUSE: u8 = 0xFF;

static PRESENT: AtomicBool = AtomicBool::new(false);
static MOUSE_ID: AtomicU8 = AtomicU8::new(NO_MOUSE);
static STATE: SpinLock<State> = SpinLock::new(State::new());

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

/// A mouse packet being assembled.
///
/// A byte lost on the way (the controller's buffer overran, say) puts the
/// stream out of step: a motion byte with bit 3 set would be taken for a
/// packet's first byte, and its low bits for buttons. Not every value can
/// be a fourth byte ([`Kind::fourth_ok`]), so a packet with another there
/// is out of step; the bytes are then taken again only where a whole
/// packet lines up with the first byte (bit 3 set) of the next, and
/// nothing is reported meanwhile. (A three-byte mouse has no such check:
/// it gets back in step at a pause, as both do.)
#[derive(Clone, Copy)]
pub struct Packet {
    bytes: [u8; 8],
    len: usize,
    kind: Kind,
    /// Buttons held after the last packet (`BUTTON_*`).
    buttons: u8,
    /// TSC of the last byte: a packet whose bytes are further apart than
    /// [`PACKET_GAP_US`] is dropped (the mouse and the driver lost step).
    last: u64,
    /// Out of step: looking for packets that line up.
    lost: bool,
}

/// What the mouse sends.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// No mouse: nothing.
    None,
    /// Three bytes: three buttons and the motion.
    Standard,
    /// And a fourth, the wheel's count from -8 to 7.
    Wheel,
    /// The count in the fourth byte's low half, buttons 4 and 5 above it.
    FiveButtons,
}

impl Kind {
    /// Of the mouse with device ID `id`.
    fn of(id: u8) -> Kind {
        match id {
            3 => Kind::Wheel,
            4 => Kind::FiveButtons,
            _ => Kind::Standard,
        }
    }

    /// Bytes of a packet.
    const fn size(self) -> usize {
        match self {
            Kind::None => 0,
            Kind::Standard => 3,
            Kind::Wheel | Kind::FiveButtons => 4,
        }
    }

    /// Whether `b` can be a packet's fourth byte. With five buttons the
    /// top two bits are clear, and -8, a count no hand reaches in one
    /// packet, is refused: a first byte with no button held looks like it.
    fn fourth_ok(self, b: u8) -> bool {
        match self {
            Kind::Wheel => (-8..=7).contains(&(b as i8)),
            Kind::FiveButtons => b & 0xC0 == 0 && b & 0x0F != 0x08,
            Kind::None | Kind::Standard => true,
        }
    }

    /// The wheel's count (positive towards the user) and the side buttons
    /// (`BUTTON_4`, `BUTTON_5`) of fourth byte `b`.
    fn fourth(self, b: u8) -> (i32, u8) {
        match self {
            Kind::Wheel => (i32::from(b as i8), 0),
            Kind::FiveButtons => (i32::from((b << 4) as i8 >> 4), (b >> 1) & (abi::BUTTON_4 | abi::BUTTON_5) as u8),
            Kind::None | Kind::Standard => (0, 0),
        }
    }
}

/// Longest pause between two bytes of one packet.
const PACKET_GAP_US: u64 = 50_000;

impl Packet {
    pub const fn new(kind: Kind) -> Self {
        Self { bytes: [0; 8], len: 0, kind, buttons: 0, last: 0, lost: false }
    }

    /// Drops the first `n` bytes held.
    fn shift(&mut self, n: usize) {
        self.bytes.copy_within(n..self.len, 0);
        self.len -= n;
    }

    /// Adds a byte that arrived at TSC `now`; returns the decoded packet
    /// when it is complete: (dx, dy, button transitions, wheel, buttons
    /// held), or None if there is nothing to report.
    pub fn add(&mut self, b: u8, now: u64) -> Option<(i32, i32, u16, i16, u32)> {
        let size = self.kind.size();
        if size == 0 {
            return None;
        }
        if self.len > 0 && now.saturating_sub(self.last) > time::us_to_ticks(PACKET_GAP_US) {
            // After a pause the next byte starts a packet.
            self.len = 0;
            self.lost = false;
        }
        self.last = now;
        if self.lost {
            if self.len == self.bytes.len() {
                self.shift(1);
            }
            self.bytes[self.len] = b;
            self.len += 1;
            return self.search();
        }
        // The first byte of every packet has bit 3 set: wait for one.
        if self.len == 0 && b & 0x08 == 0 {
            return None;
        }
        self.bytes[self.len] = b;
        self.len += 1;
        if self.len < size {
            return None;
        }
        if !self.kind.fourth_ok(self.bytes[3]) {
            self.lost = true;
            self.shift(1);
            return self.search();
        }
        self.len = 0;
        let p = self.bytes;
        self.decode(p)
    }

    /// Out of step: the first packet held that lines up with the next
    /// one's first byte, if there is one now (the bytes before it go).
    fn search(&mut self) -> Option<(i32, i32, u16, i16, u32)> {
        let size = self.kind.size();
        loop {
            while self.len > 0 && self.bytes[0] & 0x08 == 0 {
                self.shift(1);
            }
            if self.len < size + 1 {
                return None;
            }
            if self.bytes[size] & 0x08 != 0 && self.kind.fourth_ok(self.bytes[3]) {
                let p = self.bytes;
                self.shift(size);
                self.lost = false;
                return self.decode(p);
            }
            self.shift(1);
        }
    }

    /// The report of packet `p` (as many of its bytes as the kind has).
    fn decode(&mut self, p: [u8; 8]) -> Option<(i32, i32, u16, i16, u32)> {
        let b0 = p[0];
        // Nine-bit two's complement deltas (sign in byte 0); an overflow
        // bit means the motion was too large to count: take the limit.
        let axis = |v: u8, sign: bool, overflow: bool| match (overflow, sign) {
            (true, true) => -256,
            (true, false) => 255,
            (false, s) => i32::from(v) - if s { 256 } else { 0 },
        };
        let dx = axis(p[1], b0 & 0x10 != 0, b0 & 0x40 != 0);
        // The mouse counts up as positive; the screen counts down.
        let dy = -axis(p[2], b0 & 0x20 != 0, b0 & 0x80 != 0);
        // The wheel byte counts towards the user as positive; Windows
        // reports turns away from the user as positive, WHEEL_DELTA each.
        let (dz, side) = self.kind.fourth(p[3]);
        let wheel = (-dz * i32::from(abi::WHEEL_DELTA)) as i16;
        let buttons = (b0 & 0x07) | side;
        let changed = buttons ^ self.buttons;
        self.buttons = buttons;
        let mut code = if wheel != 0 { abi::MOUSE_WHEEL } else { 0 };
        for (bit, down, up) in [
            (1, abi::MOUSE_LEFT_DOWN, abi::MOUSE_LEFT_UP),
            (2, abi::MOUSE_RIGHT_DOWN, abi::MOUSE_RIGHT_UP),
            (4, abi::MOUSE_MIDDLE_DOWN, abi::MOUSE_MIDDLE_UP),
            (abi::BUTTON_4 as u8, abi::MOUSE_BUTTON_4_DOWN, abi::MOUSE_BUTTON_4_UP),
            (abi::BUTTON_5 as u8, abi::MOUSE_BUTTON_5_DOWN, abi::MOUSE_BUTTON_5_UP),
        ] {
            if changed & bit != 0 {
                code |= if buttons & bit != 0 { down } else { up };
            }
        }
        if dx == 0 && dy == 0 && code == 0 {
            return None;
        }
        Some((dx, dy, code, wheel, u32::from(buttons)))
    }
}

/// Raw key prefixes: E0 and E1 mark the next scan code.
#[derive(Clone, Copy, Default)]
pub struct RawKeys {
    prefix: u16,
}

impl RawKeys {
    pub const fn new() -> Self {
        Self { prefix: 0 }
    }

    /// Takes a scan-code byte; returns (code, KEY_* flags) when it ends a
    /// key event.
    pub fn add(&mut self, b: u8) -> Option<(u8, u16)> {
        match b {
            // Errors and buffer overruns of the keyboard.
            0x00 | 0xFF => None,
            0xE0 => {
                self.prefix = abi::KEY_E0;
                None
            }
            0xE1 => {
                self.prefix = abi::KEY_E1;
                None
            }
            _ => {
                let flags = core::mem::take(&mut self.prefix) | if b & 0x80 != 0 { abi::KEY_BREAK } else { 0 };
                Some((b & 0x7F, flags))
            }
        }
    }
}

struct State {
    keys: KeyState,
    raw: RawKeys,
    mouse: Packet,
}

impl State {
    const fn new() -> Self {
        Self { keys: KeyState::new(), raw: RawKeys::new(), mouse: Packet::new(Kind::None) }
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

/// Reads the next byte the controller has, waiting up to `ms`.
fn read_data_ms(ms: u64) -> Option<u8> {
    let end = cpu::rdtsc().saturating_add(time::us_to_ticks(ms * 1000));
    loop {
        // SAFETY: i8042 ports.
        unsafe {
            if inb(STATUS) & STATUS_OUTPUT_FULL != 0 {
                return Some(inb(DATA));
            }
        }
        if cpu::rdtsc() > end {
            return None;
        }
        core::hint::spin_loop();
    }
}

fn read_data() -> Option<u8> {
    read_data_ms(100)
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

fn read_config() -> Option<u8> {
    if command(0x20) { read_data() } else { None }
}

fn write_config(config: u8) -> bool {
    command(0x60) && write_data(config)
}

/// Sends `byte` to the mouse and waits for its acknowledgement (bytes
/// that are not a reply, left over from before, are skipped).
fn mouse_send(byte: u8) -> bool {
    if !(command(0xD4) && write_data(byte)) {
        return false;
    }
    for _ in 0..8 {
        match read_data() {
            Some(ACK) => return true,
            Some(RESEND) | None => return false,
            Some(_) => {}
        }
    }
    false
}

/// A mouse command with one argument byte.
fn mouse_send_arg(byte: u8, arg: u8) -> bool {
    mouse_send(byte) && mouse_send(arg)
}

/// Finds and sets up the mouse on the auxiliary port (with the keyboard
/// port off); returns its device ID (0: standard, 3: with a wheel, 4: and
/// five buttons).
fn init_mouse() -> Option<u8> {
    // A controller with an auxiliary port turns its clock on (the
    // configuration bit clears); one without leaves the bit set.
    if !command(0xA8) || read_config()? & CONFIG_AUX_CLOCK_OFF != 0 {
        return None;
    }
    // Reset: acknowledgement, self-test result (a mouse may take up to
    // about half a second), device ID.
    if !mouse_send(0xFF) || read_data_ms(1000)? != SELF_TEST_PASSED {
        return None;
    }
    let _ = read_data();
    // The IntelliMouse handshakes: after sample rates 200, 100, 80 the
    // device ID is 3 if the mouse has a wheel (and sends four bytes), and
    // then after 200, 200, 80 it is 4 if it has a fourth and fifth button.
    let id_after = |rates: [u8; 3]| -> Option<u8> {
        let sent = rates.iter().all(|&r| mouse_send_arg(0xF3, r)) && mouse_send(0xF2);
        if sent { read_data() } else { None }
    };
    let mut id = id_after([200, 100, 80])?;
    if id == 3 {
        id = id_after([200, 200, 80])?;
    }
    // 100 reports per second, 8 counts per millimetre, 1:1 scaling, and
    // reporting on.
    if !(mouse_send_arg(0xF3, 100) && mouse_send_arg(0xE8, 3) && mouse_send(0xE6) && mouse_send(0xF4)) {
        return None;
    }
    Some(id)
}

/// Initialises the controller, the keyboard and the mouse. `has_8042`
/// comes from the ACPI FADT (None if the firmware does not say). Returns
/// true if a keyboard controller was found.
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
    // Configuration: scan-code translation on, both clocks off for now,
    // both IRQs off (they are enabled by `enable_irq` once routed).
    let Some(config) = read_config() else { return false };
    let config = (config | CONFIG_TRANSLATE | CONFIG_KEYBOARD_CLOCK_OFF | CONFIG_AUX_CLOCK_OFF) & !(CONFIG_KEYBOARD_IRQ | CONFIG_AUX_IRQ);
    if !write_config(config) {
        return false;
    }
    match init_mouse() {
        Some(id) => {
            MOUSE_ID.store(id, Ordering::Relaxed);
            STATE.lock().mouse = Packet::new(Kind::of(id));
        }
        None => {
            let _ = command(0xA7);
        }
    }
    if !command(0xAE) {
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

/// Turns on IRQ1 (and IRQ12 with a mouse). Call after the IO-APIC pins
/// are routed, with interrupts disabled; anything that arrived meanwhile
/// is drained so the edge-triggered lines are low again.
pub fn enable_irq() {
    if !present() {
        return;
    }
    let mouse = mouse_id().is_some();
    if command(0xAD) && command(0xA7) {
        drain();
        if let Some(config) = read_config() {
            let irqs = CONFIG_KEYBOARD_IRQ | if mouse { CONFIG_AUX_IRQ } else { 0 };
            let _ = write_config(config | irqs);
        }
        let _ = command(0xAE);
        if mouse {
            let _ = command(0xA8);
        }
    }
    on_interrupt();
}

pub fn present() -> bool {
    PRESENT.load(Ordering::Relaxed)
}

/// The mouse's device ID (3: it has a wheel, 4: and five buttons), or None
/// without a mouse.
pub fn mouse_id() -> Option<u8> {
    let id = MOUSE_ID.load(Ordering::Relaxed);
    (id != NO_MOUSE).then_some(id)
}

/// IRQ1 and IRQ12: the controller has one output buffer for both devices,
/// and its status says whose byte is waiting.
pub(crate) fn on_interrupt() {
    let mut st = STATE.lock();
    // While a compositor owns the display, keys go to it alone.
    let console = !gui::display::get().is_some_and(|d| d.is_owned());
    loop {
        // SAFETY: i8042 ports.
        let status = unsafe { inb(STATUS) };
        if status & STATUS_OUTPUT_FULL == 0 {
            break;
        }
        // SAFETY: as above.
        let byte = unsafe { inb(DATA) };
        if status & STATUS_AUX_DATA != 0 {
            if let Some((dx, dy, code, wheel, buttons)) = st.mouse.add(byte, cpu::rdtsc()) {
                gui::input::pointer(dx, dy, code, wheel, buttons, abi::DEVICE_PS2);
            }
            continue;
        }
        if let Some(c) = translate(&mut st.keys, byte) {
            if console {
                input::push(c);
            }
        }
        if let Some((code, flags)) = st.raw.add(byte) {
            gui::input::key(code, flags, abi::DEVICE_PS2);
        }
    }
}
