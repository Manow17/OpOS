//! The Windows console object.
//!
//! Phase 4 has one console, the system console: what programs write is
//! drawn on the framebuffer console and mirrored to the serial port, like
//! the kernel's own messages but without any prefix. A process gets
//! handles to its input and output side (`Endpoint`s) as its standard
//! handles, or by opening `CONIN$`/`CONOUT$`.
//!
//! The console keeps the state programs set and query through kernel32:
//! input and output modes, input and output code pages (437 by default, as
//! on a US-English Windows), the text attribute and the title. Bytes
//! written are decoded in the output code page; UTF-16 written with
//! WriteConsoleW goes out as it is.
//!
//! Input is a queue of INPUT_RECORDs, fed with key events by the shell
//! while it runs a program in the foreground (keystrokes from the PS/2
//! keyboard and the serial port; see [`Console::input_byte`]) and by
//! WriteConsoleInput. Records stay queued until a program reads them:
//! ReadConsoleInput takes them as they are; ReadConsole and ReadFile turn
//! key presses into characters. In line mode (ENABLE_LINE_INPUT) they
//! collect a line, with backspace editing and, with ENABLE_ECHO_INPUT, the
//! typed characters echoed, and return it once Enter ends it (as "...\r\n";
//! what does not fit stays for the next read). Without line mode a read
//! returns the characters typed so far, waiting for at least one. With
//! ENABLE_PROCESSED_INPUT, Ctrl+C is not queued: it ends pending line reads
//! (STATUS_CANCELLED, ERROR_OPERATION_ABORTED) and starts each attached
//! process's control routine in a new thread (see [`ctrl_event`]). The
//! input handle is signaled while records are queued.

use crate::ntstatus::*;
use crate::proc::dispatcher::{self, DCell, Header, Waitable};
use crate::sched::{WaitQueue, WaitResult};
use crate::sync::SpinLock;
use alloc::collections::VecDeque;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU64, Ordering};
use opos_winabi::console as C;

/// Input mode a new console starts with (processed, line and echo input,
/// insert mode, quick edit, extended flags, auto position).
const DEFAULT_INPUT_MODE: u32 = 0x1F7;
/// Output mode a new console starts with (processed output, wrap at EOL).
const DEFAULT_OUTPUT_MODE: u32 = 0x3;
const ENABLE_PROCESSED_OUTPUT: u32 = 0x1;
const ENABLE_PROCESSED_INPUT: u32 = 0x1;
const ENABLE_LINE_INPUT: u32 = 0x2;
const ENABLE_ECHO_INPUT: u32 = 0x4;

/// INPUT_RECORD: 20 bytes; a KEY_EVENT (type 1) holds KEY_EVENT_RECORD
/// {bKeyDown i32 @4, wRepeatCount @8, wVirtualKeyCode @10,
/// wVirtualScanCode @12, UnicodeChar @14, dwControlKeyState u32 @16}.
pub type InputRecord = [u8; 20];
const KEY_EVENT: u16 = 1;
const SHIFT_PRESSED: u32 = 0x10;
const LEFT_CTRL_PRESSED: u32 = 0x08;
/// Most records the input queue holds; older ones are dropped.
const MAX_RECORDS: usize = 4096;
/// Longest line a line-mode read collects.
const MAX_LINE: usize = 4096;

/// Control events (CTRL_C_EVENT, CTRL_BREAK_EVENT).
pub const CTRL_C_EVENT: u32 = 0;
pub const CTRL_BREAK_EVENT: u32 = 1;

struct State {
    input_mode: u32,
    output_mode: u32,
    input_cp: u32,
    output_cp: u32,
    attribute: u16,
    title: Vec<u16>,
    /// Bytes of an unfinished UTF-8 sequence from the last write.
    pending: Vec<u8>,
}

/// Console input, under its own lock.
struct Input {
    records: VecDeque<InputRecord>,
    /// The line being typed (line mode).
    line: Vec<u16>,
    /// Characters of finished lines (or raw input) not read yet.
    ready: VecDeque<u16>,
    /// Bytes of a character a byte read could not hand out in full.
    bytes: VecDeque<u8>,
}

pub struct Console {
    state: SpinLock<State>,
    input: SpinLock<Input>,
    /// Readers waiting for input.
    readers: WaitQueue,
    /// Changed by every Ctrl+C: pending line reads end.
    cancels: AtomicU64,
    /// Dispatcher state of the input handle: signaled while records are
    /// queued.
    pub input_signal: DCell<Header>,
}

/// One side of a console, as a handle refers to it.
pub struct Endpoint {
    pub console: Arc<Console>,
    pub input: bool,
    /// The handle's I/O state (output handles are waitable through it).
    pub io: crate::io::FileIo,
}

impl Endpoint {
    pub fn new(console: Arc<Console>, input: bool) -> Self {
        Self { console, input, io: crate::io::FileIo::new(true) }
    }
}

static SYSTEM: SpinLock<Option<Arc<Console>>> = SpinLock::new(None);

/// The system console.
pub fn system() -> Arc<Console> {
    SYSTEM.lock().get_or_insert_with(new_console).clone()
}

/// A console in its initial state (the system console, and the
/// self-tests' own).
pub fn new_console() -> Arc<Console> {
    Arc::new(Console {
        state: SpinLock::new(State {
            input_mode: DEFAULT_INPUT_MODE,
            output_mode: DEFAULT_OUTPUT_MODE,
            input_cp: 437,
            output_cp: 437,
            attribute: 0x07,
            title: Vec::new(),
            pending: Vec::new(),
        }),
        input: SpinLock::new(Input { records: VecDeque::new(), line: Vec::new(), ready: VecDeque::new(), bytes: VecDeque::new() }),
        readers: WaitQueue::new(),
        cancels: AtomicU64::new(0),
        input_signal: DCell::new(Header::new(0)),
    })
}

/// The process the shell runs in the foreground: Ctrl+C ends it if it has
/// no control routine (a boot program). 0 = none.
static FOREGROUND: AtomicU64 = AtomicU64::new(0);

pub fn set_foreground(pid: u64) {
    FOREGROUND.store(pid, Ordering::Release);
}

/// A key-down or key-up event for character `c`.
fn key_record(down: bool, c: u16, vk: u16, state: u32) -> InputRecord {
    let mut r = [0u8; 20];
    r[0..2].copy_from_slice(&KEY_EVENT.to_le_bytes());
    r[4..8].copy_from_slice(&i32::from(down).to_le_bytes());
    r[8..10].copy_from_slice(&1u16.to_le_bytes());
    r[10..12].copy_from_slice(&vk.to_le_bytes());
    r[14..16].copy_from_slice(&c.to_le_bytes());
    r[16..20].copy_from_slice(&state.to_le_bytes());
    r
}

/// The character of a key-down record (None for other records and for
/// keys without one).
fn key_char(r: &InputRecord) -> Option<u16> {
    let kind = u16::from_le_bytes([r[0], r[1]]);
    let down = i32::from_le_bytes(r[4..8].try_into().unwrap()) != 0;
    let c = u16::from_le_bytes([r[14], r[15]]);
    (kind == KEY_EVENT && down && c != 0).then_some(c)
}

/// What a byte from the keyboard or serial port types: (character,
/// virtual key, control key state). Enter is CR, as on Windows.
fn key_of(b: u8) -> (u16, u16, u32) {
    match b {
        b'\n' | b'\r' => (0x0D, 0x0D, 0),
        0x08 | 0x7F => (0x08, 0x08, 0),
        b'\t' => (0x09, 0x09, 0),
        0x1B => (0x1B, 0x1B, 0),
        // Ctrl+letter.
        0x01..=0x1A => (u16::from(b), u16::from(b'A' + b - 1), LEFT_CTRL_PRESSED),
        b'a'..=b'z' => (u16::from(b), u16::from(b.to_ascii_uppercase()), 0),
        b'A'..=b'Z' => (u16::from(b), u16::from(b), SHIFT_PRESSED),
        b'0'..=b'9' | b' ' => (u16::from(b), u16::from(b), 0),
        _ => (u16::from(b), 0, 0),
    }
}

/// The 16 console colours (attribute nibbles) as RGB.
const PALETTE: [u32; 16] = [
    0x0C0C0C, 0x0037DA, 0x13A10E, 0x3A96DD, 0xC50F1F, 0x881798, 0xC19C00, 0xCCCCCC, //
    0x767676, 0x3B78FF, 0x16C60C, 0x61D6D6, 0xE74856, 0xB4009E, 0xF9F1A5, 0xF2F2F2,
];

impl Console {
    /// Draws UTF-16 text (WriteConsoleW).
    pub fn write_wide(&self, text: &[u16]) {
        let (processed, attribute) = {
            let s = self.state.lock();
            (s.output_mode & ENABLE_PROCESSED_OUTPUT != 0, s.attribute)
        };
        self.render(char::decode_utf16(text.iter().copied()).map(|c| c.unwrap_or('\u{FFFD}')), processed, attribute);
    }

    /// Draws bytes in the output code page (WriteFile, WriteConsoleA).
    pub fn write(&self, bytes: &[u8]) {
        let (processed, attribute, cp, mut pending) = {
            let mut s = self.state.lock();
            (s.output_mode & ENABLE_PROCESSED_OUTPUT != 0, s.attribute, s.output_cp, core::mem::take(&mut s.pending))
        };
        let mut wide = Vec::new();
        if cp == opos_rtl::nls::UTF8 {
            // A UTF-8 sequence may be split across writes: keep its start.
            pending.extend_from_slice(bytes);
            let complete = utf8_complete_prefix(&pending);
            let _ = opos_rtl::nls::decode(cp, &pending[..complete], 0, |u| wide.push(u));
            let rest = pending[complete..].to_vec();
            self.state.lock().pending = rest;
        } else {
            let cp = if opos_rtl::nls::supported(cp) { cp } else { 437 };
            let _ = opos_rtl::nls::decode(cp, bytes, 0, |u| wide.push(u));
        }
        self.render(char::decode_utf16(wide.iter().copied()).map(|c| c.unwrap_or('\u{FFFD}')), processed, attribute);
    }

    fn render(&self, text: impl Iterator<Item = char>, processed: bool, attribute: u16) {
        struct Text<I>(core::cell::Cell<Option<I>>, bool);
        impl<I: Iterator<Item = char>> core::fmt::Display for Text<I> {
            fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
                use core::fmt::Write;
                let Some(it) = self.0.take() else { return Ok(()) };
                for c in it {
                    match c {
                        // The framebuffer console moves to a new line on
                        // '\n' alone; a carriage return before it adds
                        // nothing.
                        '\r' if self.1 => {}
                        '\u{7}' if self.1 => {}
                        _ => f.write_char(c)?,
                    }
                }
                Ok(())
            }
        }
        let rgb = PALETTE[usize::from(attribute & 0xF)];
        crate::log::print_colored(rgb, format_args!("{}", Text(core::cell::Cell::new(Some(text)), processed)));
    }

    /// Handles a console IOCTL; returns the bytes written to `out`.
    pub fn ioctl(self: &Arc<Self>, input: bool, code: u32, data: &[u8], out: &mut [u8]) -> Result<usize, NtStatus> {
        let u32_in = || data.get(..4).map(|b| u32::from_le_bytes(b.try_into().unwrap())).ok_or(INVALID_PARAMETER);
        let put_u32 = |out: &mut [u8], v: u32| -> Result<usize, NtStatus> {
            out.get_mut(..4).ok_or(BUFFER_TOO_SMALL)?.copy_from_slice(&v.to_le_bytes());
            Ok(4)
        };
        match code {
            C::GET_MODE => {
                let s = self.state.lock();
                put_u32(out, if input { s.input_mode } else { s.output_mode })
            }
            C::SET_MODE => {
                let m = u32_in()?;
                let mut s = self.state.lock();
                if input {
                    // Echo needs line mode (as SetConsoleMode checks).
                    if m & !0x3FF != 0 || (m & ENABLE_ECHO_INPUT != 0 && m & ENABLE_LINE_INPUT == 0) {
                        return Err(INVALID_PARAMETER);
                    }
                    s.input_mode = m;
                } else {
                    if m & !0x1F != 0 {
                        return Err(INVALID_PARAMETER);
                    }
                    s.output_mode = m;
                }
                Ok(0)
            }
            C::WRITE_CONSOLE_W => {
                if input {
                    return Err(INVALID_HANDLE);
                }
                let wide: Vec<u16> = data.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
                self.write_wide(&wide);
                put_u32(out, wide.len() as u32)
            }
            C::GET_INPUT_CP => put_u32(out, self.state.lock().input_cp),
            C::GET_OUTPUT_CP => put_u32(out, self.state.lock().output_cp),
            C::SET_INPUT_CP | C::SET_OUTPUT_CP => {
                let cp = u32_in()?;
                if !opos_rtl::nls::supported(cp) {
                    return Err(INVALID_PARAMETER);
                }
                let mut s = self.state.lock();
                if code == C::SET_INPUT_CP {
                    s.input_cp = cp;
                } else {
                    s.output_cp = cp;
                    s.pending.clear();
                }
                Ok(0)
            }
            C::SET_TEXT_ATTRIBUTE => {
                let a = data.get(..2).map(|b| u16::from_le_bytes([b[0], b[1]])).ok_or(INVALID_PARAMETER)?;
                self.state.lock().attribute = a;
                Ok(0)
            }
            C::GET_SCREEN_BUFFER_INFO => {
                let (cols, rows) = crate::console::geometry().map_or((80, 25), |(c, r, _)| (c as i16, r as i16));
                let attribute = self.state.lock().attribute;
                let info = C::ScreenBufferInfo {
                    size: C::Coord { x: cols, y: rows },
                    cursor: C::Coord { x: 0, y: rows - 1 },
                    attributes: attribute,
                    window: C::SmallRect { left: 0, top: 0, right: cols - 1, bottom: rows - 1 },
                    maximum_window_size: C::Coord { x: cols, y: rows },
                };
                let n = size_of::<C::ScreenBufferInfo>();
                // SAFETY: a plain repr(C) struct of integers.
                let bytes = unsafe { core::slice::from_raw_parts(&raw const info as *const u8, n) };
                out.get_mut(..n).ok_or(BUFFER_TOO_SMALL)?.copy_from_slice(bytes);
                Ok(n)
            }
            C::SET_TITLE => {
                let t: Vec<u16> = data.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take(1024).collect();
                self.state.lock().title = t;
                Ok(0)
            }
            C::GET_TITLE => {
                let s = self.state.lock();
                let n = (s.title.len() * 2).min(out.len());
                for (i, c) in s.title.iter().enumerate().take(n / 2) {
                    out[2 * i..2 * i + 2].copy_from_slice(&c.to_le_bytes());
                }
                Ok(n)
            }
            C::GET_NUMBER_OF_INPUT_EVENTS | C::FLUSH_INPUT | C::READ_INPUT | C::WRITE_INPUT | C::READ_CONSOLE_W if !input => Err(INVALID_HANDLE),
            C::GET_NUMBER_OF_INPUT_EVENTS => put_u32(out, self.input.lock().records.len() as u32),
            C::FLUSH_INPUT => {
                self.flush_input();
                Ok(0)
            }
            C::READ_INPUT => {
                // Removing waits for at least one record (ReadConsoleInput);
                // peeking never waits.
                let remove = u32_in()? & 1 != 0;
                let records = self.read_records(out.len() / 20, remove, crate::proc::current_killed)?;
                for (i, r) in records.iter().enumerate() {
                    out[20 * i..20 * i + 20].copy_from_slice(r);
                }
                Ok(records.len() * 20)
            }
            C::WRITE_INPUT => {
                let records: Vec<InputRecord> = data.chunks_exact(20).map(|c| c.try_into().unwrap()).collect();
                let n = self.push_records(&records);
                put_u32(out, n as u32)
            }
            C::READ_CONSOLE_W => {
                let chars = self.read_chars(out.len() / 2, crate::proc::current_killed)?;
                for (i, c) in chars.iter().enumerate() {
                    out[2 * i..2 * i + 2].copy_from_slice(&c.to_le_bytes());
                }
                Ok(chars.len() * 2)
            }
            C::GENERATE_CTRL_EVENT => {
                let event = u32_in()?;
                let group = data.get(4..12).map_or(0, |b| u64::from_le_bytes(b.try_into().unwrap()));
                if event > CTRL_BREAK_EVENT {
                    return Err(INVALID_PARAMETER);
                }
                ctrl_event(event, group);
                Ok(0)
            }
            _ => Err(NOT_IMPLEMENTED),
        }
    }
}

/// The length of the longest prefix of `b` that does not end inside a
/// UTF-8 sequence.
fn utf8_complete_prefix(b: &[u8]) -> usize {
    let n = b.len();
    for back in 1..=n.min(3) {
        let c = b[n - back];
        if c & 0xC0 != 0x80 {
            let need = match c {
                0xC0..=0xDF => 2,
                0xE0..=0xEF => 3,
                0xF0..=0xF7 => 4,
                _ => 1,
            };
            return if need > back { n - back } else { n };
        }
    }
    n
}

impl Console {
    fn input_mode(&self) -> u32 {
        self.state.lock().input_mode
    }

    /// Sets the input handle's signal state. Call with the input lock held,
    /// so that the state always follows the queue.
    fn set_signal(self: &Arc<Self>, queued: bool) {
        let mut g = dispatcher::lock();
        self.input_signal.get(&mut g).signal = i32::from(queued);
        if queued {
            dispatcher::wake_waiters(&mut g, &Waitable::ConsoleInput(self.clone()));
        }
    }

    /// A byte typed on the keyboard or the serial port (see `input`): a
    /// key press and release, or with processed input, Ctrl+C.
    pub fn input_byte(self: &Arc<Self>, b: u8) {
        if b == 0x03 && self.input_mode() & ENABLE_PROCESSED_INPUT != 0 {
            self.input.lock().line.clear();
            self.cancels.fetch_add(1, Ordering::AcqRel);
            self.readers.wake_all();
            ctrl_event(CTRL_C_EVENT, 0);
            return;
        }
        let (c, vk, state) = key_of(b);
        self.push_records(&[key_record(true, c, vk, state), key_record(false, c, vk, state)]);
    }

    /// Queues input records (WriteConsoleInput); returns how many.
    pub fn push_records(self: &Arc<Self>, records: &[InputRecord]) -> usize {
        {
            let mut i = self.input.lock();
            for r in records {
                if i.records.len() >= MAX_RECORDS {
                    i.records.pop_front();
                }
                i.records.push_back(*r);
            }
            self.set_signal(!i.records.is_empty());
        }
        self.readers.wake_all();
        records.len()
    }

    /// Discards queued records and any typed but unread input.
    pub fn flush_input(self: &Arc<Self>) {
        let mut i = self.input.lock();
        i.records.clear();
        i.line.clear();
        i.ready.clear();
        i.bytes.clear();
        self.set_signal(false);
    }

    /// Up to `max` records, removed or (peek) left queued. Removing waits
    /// until there is at least one.
    pub fn read_records(self: &Arc<Self>, max: usize, remove: bool, interrupted: impl Fn() -> bool) -> Result<Vec<InputRecord>, NtStatus> {
        loop {
            {
                let mut i = self.input.lock();
                if !i.records.is_empty() || !remove || max == 0 {
                    let n = max.min(i.records.len());
                    let out: Vec<InputRecord> = if remove { i.records.drain(..n).collect() } else { i.records.iter().take(n).copied().collect() };
                    if remove {
                        self.set_signal(!i.records.is_empty());
                    }
                    return Ok(out);
                }
            }
            let r = self.readers.wait_timeout(|| !self.input.lock().records.is_empty(), None, &interrupted);
            if r == WaitResult::Interrupted {
                return Err(THREAD_IS_TERMINATING);
            }
        }
    }

    /// Up to `max` characters of input (ReadConsoleW): in line mode from
    /// a finished line, else what has been typed; waits until there is
    /// some. A Ctrl+C while waiting ends the read with STATUS_CANCELLED.
    pub fn read_chars(self: &Arc<Self>, max: usize, interrupted: impl Fn() -> bool) -> Result<Vec<u16>, NtStatus> {
        if max == 0 {
            return Ok(Vec::new());
        }
        let cancels = self.cancels.load(Ordering::Acquire);
        loop {
            let mode = self.input_mode();
            let echo_on = mode & (ENABLE_LINE_INPUT | ENABLE_ECHO_INPUT) == ENABLE_LINE_INPUT | ENABLE_ECHO_INPUT;
            let mut echo: Vec<u16> = Vec::new();
            let got = {
                let mut i = self.input.lock();
                if mode & ENABLE_LINE_INPUT != 0 {
                    while i.ready.is_empty() {
                        let Some(r) = i.records.pop_front() else { break };
                        match key_char(&r) {
                            Some(0x0D) => {
                                let line = core::mem::take(&mut i.line);
                                i.ready.extend(line);
                                i.ready.extend([0x0D, 0x0A]);
                                if echo_on {
                                    echo.extend([0x0D, 0x0A]);
                                }
                            }
                            Some(0x08) => {
                                if i.line.pop().is_some() && echo_on {
                                    echo.extend([0x08, 0x20, 0x08]);
                                }
                            }
                            Some(c) if i.line.len() < MAX_LINE => {
                                i.line.push(c);
                                if echo_on {
                                    echo.push(c);
                                }
                            }
                            _ => {}
                        }
                    }
                } else {
                    while let Some(r) = i.records.pop_front() {
                        if let Some(c) = key_char(&r) {
                            i.ready.push_back(c);
                        }
                    }
                }
                let queued = !i.records.is_empty();
                self.set_signal(queued);
                let n = max.min(i.ready.len());
                (n > 0).then(|| i.ready.drain(..n).collect::<Vec<u16>>())
            };
            if !echo.is_empty() {
                self.write_wide(&echo);
            }
            if let Some(chars) = got {
                return Ok(chars);
            }
            if self.cancels.load(Ordering::Acquire) != cancels {
                return Err(CANCELLED);
            }
            let r = self.readers.wait_timeout(
                || !self.input.lock().records.is_empty() || self.cancels.load(Ordering::Acquire) != cancels,
                None,
                &interrupted,
            );
            if r == WaitResult::Interrupted {
                return Err(THREAD_IS_TERMINATING);
            }
        }
    }

    /// Up to `max` bytes of input in the input code page (ReadFile,
    /// ReadConsoleA), read as [`read_chars`](Self::read_chars) reads.
    pub fn read_bytes(self: &Arc<Self>, max: usize, interrupted: impl Fn() -> bool) -> Result<Vec<u8>, NtStatus> {
        if max == 0 {
            return Ok(Vec::new());
        }
        {
            let mut i = self.input.lock();
            if !i.bytes.is_empty() {
                let n = max.min(i.bytes.len());
                return Ok(i.bytes.drain(..n).collect());
            }
        }
        let chars = self.read_chars(max, interrupted)?;
        let cp = self.state.lock().input_cp;
        let cp = if opos_rtl::nls::supported(cp) { cp } else { 437 };
        let mut bytes = Vec::new();
        let _ = opos_rtl::nls::encode(cp, &chars, 0, Some(b'?'), |b| bytes.push(b));
        if bytes.len() > max {
            let rest = bytes.split_off(max);
            self.input.lock().bytes.extend(rest);
        }
        Ok(bytes)
    }
}

/// Sends control event `event` (CTRL_C_EVENT, CTRL_BREAK_EVENT) to the
/// processes on the console (all of them for group 0, else the process
/// whose id is `group`): each one that registered a control routine (every
/// process with kernel32) runs it in a new thread, as on Windows. The
/// foreground process of the shell, if it has none, is ended with
/// STATUS_CONTROL_C_EXIT.
pub fn ctrl_event(event: u32, group: u64) {
    let foreground = FOREGROUND.load(Ordering::Acquire);
    for p in crate::proc::processes() {
        if group != 0 && p.pid != group {
            continue;
        }
        let routine = p.ctrl_routine.load(Ordering::Acquire);
        if routine != 0 && p.thread_entry != 0 {
            if let Err(e) = crate::proc::create_thread(&p, p.thread_entry, routine, u64::from(event), 0) {
                kprintln!("console: no control thread for process {}: {:#010x}", p.pid, e as u32);
            }
        } else if group == 0 && p.pid == foreground {
            crate::proc::terminate(&p, CONTROL_C_EXIT);
        }
    }
}
