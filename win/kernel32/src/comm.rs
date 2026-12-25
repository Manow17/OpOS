//! Serial ports and tapes. OpOS has neither, so no handle is one, and the
//! functions that take a handle say so, of a file with another error than of
//! the rest (measured on Windows, k32comm.c). BuildCommDCB only reads a text.
//!
//! Its text is as the `mode` command takes it: either values in their order
//! (`9600,n,8,1`, then `x` for XON/XOFF or `p` for the hardware's handshake),
//! which also set the flow control, or names with values (`baud=9600
//! parity=n`), which leave alone what they do not name. In both the stop bits
//! are one unless they are given, or two for 110 baud.

use crate::error::{ERROR_INVALID_HANDLE, ERROR_INVALID_PARAMETER, refuse};
use crate::file::{GetFileType, ansi_arg, wide_z};
use alloc::vec::Vec;

/// The error of a handle that is no port and no tape.
fn neither(handle: usize) -> u32 {
    const FILE_TYPE_DISK: u32 = 1;
    if GetFileType(handle) == FILE_TYPE_DISK { ERROR_INVALID_PARAMETER } else { ERROR_INVALID_HANDLE }
}

macro_rules! no_port {
    ($($name:ident)*) => {$(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name(handle: usize) -> i32 {
            refuse(neither(handle))
        }
    )*};
}

no_port! {
    ClearCommBreak ClearCommError GetCommConfig GetCommMask GetCommModemStatus GetCommProperties GetCommState GetCommTimeouts
    PurgeComm SetCommBreak SetCommConfig SetCommMask SetCommState SetCommTimeouts SetupComm TransmitCommChar WaitCommEvent
}

#[unsafe(no_mangle)]
pub extern "system" fn EscapeCommFunction(handle: usize, function: u32) -> i32 {
    // SETXOFF, the first, to CLRBREAK.
    refuse(if (1..=9).contains(&function) { neither(handle) } else { ERROR_INVALID_PARAMETER })
}

macro_rules! no_tape {
    ($($name:ident)*) => {$(
        /// Returns the error itself.
        #[unsafe(no_mangle)]
        pub extern "system" fn $name(handle: usize) -> u32 {
            neither(handle)
        }
    )*};
}

no_tape! { CreateTapePartition EraseTape GetTapeParameters GetTapePosition GetTapeStatus PrepareTape SetTapeParameters SetTapePosition WriteTapemark }

/// DCB.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Dcb {
    length: u32,
    baud: u32,
    flags: u32,
    reserved: u16,
    xon_limit: u16,
    xoff_limit: u16,
    data_bits: u8,
    parity: u8,
    stop_bits: u8,
    characters: [i8; 5],
    reserved1: u16,
}

const _: () = assert!(size_of::<Dcb>() == 28);

/// The fields of a DCB's flags: a mask and the value that is "on".
mod flag {
    pub const CTS_FLOW: (u32, u32) = (1 << 2, 1 << 2);
    pub const DSR_FLOW: (u32, u32) = (1 << 3, 1 << 3);
    pub const DTR: (u32, u32) = (3 << 4, 1 << 4);
    pub const DSR_SENSITIVE: (u32, u32) = (1 << 6, 1 << 6);
    /// Both directions.
    pub const XON_XOFF: (u32, u32) = (3 << 8, 3 << 8);
    pub const RTS: (u32, u32) = (3 << 12, 1 << 12);
    /// DTR_CONTROL_HANDSHAKE and RTS_CONTROL_HANDSHAKE.
    pub const HANDSHAKE: u32 = 2 << 4 | 2 << 12;
}

impl Dcb {
    fn switch(&mut self, (mask, on): (u32, u32), is_on: bool) {
        self.flags = self.flags & !mask | if is_on { on } else { 0 };
    }

    fn set_baud(&mut self, text: &[u8]) -> Option<()> {
        /// The rates that two digits stand for.
        const SHORT: [(u32, u32); 9] = [(11, 110), (15, 150), (30, 300), (60, 600), (12, 1200), (24, 2400), (48, 4800), (96, 9600), (19, 19200)];
        if text.is_empty() || !text.iter().all(u8::is_ascii_digit) {
            return None;
        }
        let n = text.iter().fold(0u32, |n, c| n.wrapping_mul(10).wrapping_add(u32::from(c - b'0')));
        self.baud = SHORT.iter().find(|s| s.0 == n).map_or(n, |s| s.1);
        Some(())
    }

    fn set_parity(&mut self, text: &[u8]) -> Option<()> {
        self.parity = [b"n", b"o", b"e", b"m", b"s"].iter().position(|p| p[..] == *text)? as u8;
        Some(())
    }

    fn set_data_bits(&mut self, text: &[u8]) -> Option<()> {
        self.data_bits = match text {
            [n @ b'5'..=b'8'] => n - b'0',
            _ => return None,
        };
        Some(())
    }

    fn set_stop_bits(&mut self, text: &[u8]) -> Option<()> {
        self.stop_bits = [&b"1"[..], b"1.5", b"2"].iter().position(|s| *s == text)? as u8;
        Some(())
    }

    /// `9600,n,8,1,x`: what is left out, or empty, stays.
    fn set_in_order(&mut self, text: &[u8]) -> Option<()> {
        for (i, value) in text.split(|&c| c == b',').enumerate() {
            match i {
                0 => self.set_baud(value)?,
                _ if value.is_empty() => {}
                1 => self.set_parity(value)?,
                2 => self.set_data_bits(value)?,
                3 => self.set_stop_bits(value)?,
                4 if matches!(value, b"x" | b"p") => {}
                _ => return None,
            }
        }
        let (software, hardware) = (text.ends_with(b",x"), text.ends_with(b",p"));
        self.switch(flag::XON_XOFF, software);
        self.switch(flag::CTS_FLOW, hardware);
        self.switch(flag::DSR_FLOW, hardware);
        self.switch(flag::DTR, !hardware);
        self.switch(flag::RTS, !hardware);
        if hardware {
            self.flags |= flag::HANDSHAKE;
        }
        Some(())
    }

    /// `name=value`.
    fn set_named(&mut self, text: &[u8]) -> Option<()> {
        let at = text.iter().position(|&c| c == b'=')?;
        let (name, value) = (&text[..at], &text[at + 1..]);
        let field = match name {
            b"baud" => return self.set_baud(value),
            b"parity" => return self.set_parity(value),
            b"data" => return self.set_data_bits(value),
            b"stop" => return self.set_stop_bits(value),
            // The timeouts are BuildCommDCBAndTimeouts's.
            b"to" => None,
            b"xon" => Some(flag::XON_XOFF),
            b"odsr" => Some(flag::DSR_FLOW),
            b"octs" => Some(flag::CTS_FLOW),
            b"dtr" => Some(flag::DTR),
            b"rts" => Some(flag::RTS),
            b"idsr" => Some(flag::DSR_SENSITIVE),
            _ => return None,
        };
        let on = match value {
            b"on" => true,
            b"off" => false,
            _ => return None,
        };
        if let Some(field) = field {
            self.switch(field, on);
        }
        Some(())
    }

    fn set(&mut self, text: &[u8]) -> Option<()> {
        self.stop_bits = u8::MAX;
        let mut words = text.split(|&c| c == b' ').filter(|w| !w.is_empty()).peekable();
        let first = words.peek().copied().unwrap_or_default();
        if first.contains(&b'=') {
            words.try_for_each(|w| self.set_named(w))?;
        } else if let Some(word) = words.next() {
            self.set_in_order(word)?;
            if words.next().is_some() {
                return None;
            }
        }
        if self.stop_bits == u8::MAX {
            self.stop_bits = if self.baud == 110 { 2 } else { 0 };
        }
        Some(())
    }
}

/// The text without the port it may begin with: `COM`, a digit and a colon
/// or a blank.
fn without_port(text: &[u8]) -> &[u8] {
    match text {
        [b'c', b'o', b'm', b'1'..=b'9', rest @ ..] => rest.strip_prefix(b":").unwrap_or(rest),
        _ => text,
    }
}

unsafe fn build(text: &[u16], dcb: *mut Dcb) -> i32 {
    let lower: Vec<u8> = text.iter().map(|&c| u8::try_from(c).unwrap_or(b'?').to_ascii_lowercase()).collect();
    // SAFETY: the caller's DCB.
    let mut new = unsafe { dcb.read_unaligned() };
    // Blanks may only stand after a port.
    if lower.first() == Some(&b' ') || new.set(without_port(&lower)).is_none() {
        return refuse(ERROR_INVALID_PARAMETER);
    }
    // SAFETY: as above.
    unsafe { dcb.write_unaligned(new) };
    1
}

/// # Safety
/// `text` ends with a NUL; `dcb` is a DCB.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn BuildCommDCBW(text: *const u16, dcb: *mut Dcb) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { build(wide_z(text), dcb) }
}

/// # Safety
/// `text` ends with a NUL; `dcb` is a DCB.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn BuildCommDCBA(text: *const u8, dcb: *mut Dcb) -> i32 {
    // SAFETY: the caller's contract; the copy ends with a NUL.
    unsafe { build(wide_z(ansi_arg(text).as_ptr()), dcb) }
}
