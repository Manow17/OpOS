//! Console input.
//!
//! Input is a queue of INPUT_RECORDs, fed with key events by the
//! console's Terminal (HOST_WRITE_INPUT), by the kernel shell while it runs
//! a program in the foreground on the system console (keystrokes from the
//! PS/2 keyboard and the serial port; see [`Console::input_byte`]) and by
//! WriteConsoleInput. Records stay queued until a program reads them:
//! ReadConsoleInput takes them as they are; ReadConsole and ReadFile turn
//! key presses into characters. In line mode (ENABLE_LINE_INPUT) they
//! collect a line, with backspace editing and, with ENABLE_ECHO_INPUT, the
//! typed characters echoed to the screen buffer shown, and return it once
//! Enter ends it (as "...\r\n"; what does not fit stays for the next read).
//! Without line mode a read returns the characters typed so far, waiting
//! for at least one. With ENABLE_PROCESSED_INPUT, Ctrl+C is not queued: it
//! ends pending line reads (STATUS_CANCELLED, ERROR_OPERATION_ABORTED) and
//! sends CTRL_C_EVENT to the processes attached. Ctrl+Break always sends
//! CTRL_BREAK_EVENT. The input handle is signaled while records are
//! queued.

use super::{CTRL_BREAK_EVENT, CTRL_C_EVENT, Console, put_u32, u32_at};
use crate::ntstatus::*;
use crate::proc::dispatcher::{self, Waitable};
use crate::sched::WaitResult;
use alloc::collections::VecDeque;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::Ordering;
use opos_winabi::console as C;

const ENABLE_PROCESSED_INPUT: u32 = 0x1;
const ENABLE_LINE_INPUT: u32 = 0x2;
const ENABLE_ECHO_INPUT: u32 = 0x4;
const ENABLE_INSERT_MODE: u32 = 0x20;
const ENABLE_QUICK_EDIT_MODE: u32 = 0x40;
const ENABLE_EXTENDED_FLAGS: u32 = 0x80;
const ENABLE_AUTO_POSITION: u32 = 0x100;

/// INPUT_RECORD: 20 bytes; a KEY_EVENT (type 1) holds KEY_EVENT_RECORD
/// {bKeyDown i32 @4, wRepeatCount @8, wVirtualKeyCode @10,
/// wVirtualScanCode @12, UnicodeChar @14, dwControlKeyState u32 @16}.
pub type InputRecord = [u8; 20];
const KEY_EVENT: u16 = 1;
const SHIFT_PRESSED: u32 = 0x10;
const LEFT_CTRL_PRESSED: u32 = 0x08;
const RIGHT_CTRL_PRESSED: u32 = 0x04;
/// VK_CANCEL: Ctrl+Break.
const VK_CANCEL: u16 = 0x03;
/// Most records the input queue holds; older ones are dropped.
const MAX_RECORDS: usize = 4096;
/// Longest line a line-mode read collects.
const MAX_LINE: usize = 4096;

/// Console input, under its own lock.
pub(super) struct Input {
    records: VecDeque<InputRecord>,
    /// The line being typed (line mode).
    line: Vec<u16>,
    /// Characters of finished lines (or raw input) not read yet.
    ready: VecDeque<u16>,
    /// Bytes of a character a byte read could not hand out in full.
    bytes: VecDeque<u8>,
}

impl Input {
    pub(super) fn new() -> Self {
        Self { records: VecDeque::new(), line: Vec::new(), ready: VecDeque::new(), bytes: VecDeque::new() }
    }
}

/// A key-down or key-up event for character `c`.
pub(super) fn key_record(down: bool, c: u16, vk: u16, state: u32) -> InputRecord {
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
    let (down, _, c, _) = key_fields(r)?;
    (down && c != 0).then_some(c)
}

/// A key event's (down, virtual key, character, control key state).
fn key_fields(r: &InputRecord) -> Option<(bool, u16, u16, u32)> {
    let kind = u16::from_le_bytes([r[0], r[1]]);
    let down = i32::from_le_bytes(r[4..8].try_into().unwrap()) != 0;
    let vk = u16::from_le_bytes([r[10], r[11]]);
    let c = u16::from_le_bytes([r[14], r[15]]);
    let state = u32::from_le_bytes(r[16..20].try_into().unwrap());
    (kind == KEY_EVENT).then_some((down, vk, c, state))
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

    /// Ctrl+C typed with processed input: pending line reads end and the
    /// processes attached get CTRL_C_EVENT.
    fn ctrl_c(self: &Arc<Self>) {
        self.input.lock().line.clear();
        self.cancels.fetch_add(1, Ordering::AcqRel);
        self.readers.wake_all();
        self.ctrl_event(CTRL_C_EVENT, 0);
    }

    /// A byte typed on the keyboard or the serial port (see `input`): a
    /// key press and release, or with processed input, Ctrl+C.
    pub fn input_byte(self: &Arc<Self>, b: u8) {
        if b == 0x03 && self.input_mode() & ENABLE_PROCESSED_INPUT != 0 {
            self.ctrl_c();
            return;
        }
        let (c, vk, state) = key_of(b);
        self.push_records(&[key_record(true, c, vk, state), key_record(false, c, vk, state)]);
    }

    /// Records typed in the Terminal: Ctrl+C (with processed input) and
    /// Ctrl+Break become control events, the rest is queued.
    pub(super) fn host_input(self: &Arc<Self>, records: &[InputRecord]) {
        let processed = self.input_mode() & ENABLE_PROCESSED_INPUT != 0;
        let mut queue = Vec::with_capacity(records.len());
        for r in records {
            if let Some((down, vk, c, state)) = key_fields(r) {
                let ctrl = state & (LEFT_CTRL_PRESSED | RIGHT_CTRL_PRESSED) != 0;
                if vk == VK_CANCEL && ctrl {
                    if down {
                        self.ctrl_event(CTRL_BREAK_EVENT, 0);
                    }
                    continue;
                }
                if processed && c == 0x03 {
                    if down {
                        self.ctrl_c();
                    }
                    continue;
                }
            }
            queue.push(*r);
        }
        if !queue.is_empty() {
            self.push_records(&queue);
        }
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

    /// Characters typed as if on the keyboard (answers to VT queries).
    pub(super) fn type_chars(self: &Arc<Self>, chars: &[u16]) {
        let mut records = Vec::with_capacity(chars.len() * 2);
        for &c in chars {
            records.push(key_record(true, c, 0, 0));
            records.push(key_record(false, c, 0, 0));
        }
        self.push_records(&records);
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
                self.echo(&echo);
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

    /// The requests of an input handle.
    pub fn input_ioctl(self: &Arc<Self>, code: u32, data: &[u8], out: &mut [u8]) -> Result<usize, NtStatus> {
        match code {
            C::GET_MODE => put_u32(out, self.input_mode()),
            C::SET_MODE => {
                let m = u32_at(data, 0)?;
                // Insert mode, quick edit and auto position come with
                // ENABLE_EXTENDED_FLAGS (Windows reports it with them).
                let extended = if m & (ENABLE_INSERT_MODE | ENABLE_QUICK_EDIT_MODE | ENABLE_AUTO_POSITION) != 0 { ENABLE_EXTENDED_FLAGS } else { 0 };
                self.state.lock().input_mode = m | extended;
                // Unknown bits and echo without line mode fail, but the
                // mode is taken all the same (measured).
                if m & !0x3FF != 0 || (m & ENABLE_ECHO_INPUT != 0 && m & ENABLE_LINE_INPUT == 0) {
                    return Err(INVALID_PARAMETER);
                }
                Ok(0)
            }
            C::GET_NUMBER_OF_INPUT_EVENTS => put_u32(out, self.input.lock().records.len() as u32),
            C::FLUSH_INPUT => {
                self.flush_input();
                Ok(0)
            }
            C::READ_INPUT => {
                // Removing waits for at least one record (ReadConsoleInput);
                // peeking never waits.
                let remove = u32_at(data, 0)? & 1 != 0;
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
            // Output requests on an input handle.
            _ if super::output::is_output_request(code) => Err(INVALID_HANDLE),
            _ => Err(NOT_IMPLEMENTED),
        }
    }
}
