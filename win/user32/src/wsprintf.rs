//! `wsprintfA`, `wsprintfW`, `wvsprintfA` and `wvsprintfW`: user32's own
//! small formatter, which older Win32 programs use instead of the C
//! runtime's (found missing by the real GUI programs of piece 15).
//!
//! What it takes, as documented for Windows: `%[-][#][0][width][.precision]
//! type`, with no `*`; types `c`, `C`, `d`, `i`, `u`, `x`, `X`, `s`, `S`
//! and `p`, the sizes `h` (`hc`, `hs`: always single-byte; `hd`, `hi`: a
//! short, while `hu` and `hx` take the whole 32 bits, as measured), `l`
//! (`lc`, `ls`: always wide; `ld`: the same 32 bits as `d`) and `I64`
//! (64-bit numbers); `%%` is a percent sign, an unknown type the letter
//! itself (unpadded, taking no argument). Lower-case `c` and `s` are the function's own kind of character
//! (bytes for the A form, UTF-16 for the W form), upper-case the other
//! kind, converted through the ANSI code page. `#` puts `0x` or `0X`
//! before a hexadecimal number (also before 0), outside the width, which
//! counts only the sign and the digits; precision is the least
//! number of digits of a number (a 0 still shows with precision 0; `%p`
//! has 16 unless a precision is given) and the most characters taken from
//! a string. `0` pads strings and characters too, and numbers only when no
//! precision is given (a left-justified string is followed by zeros).
//! Flags are `-` and `#` in any order, then `0`. Widths and precisions are read as 32-bit numbers
//! that wrap: a width whose padding comes out negative as a 32-bit number
//! pads nothing, a negative precision is none. A NULL string adds nothing.
//! The output is cut at 1024 characters, the terminating NUL after them;
//! the count of characters is returned. A number's field is built from
//! its last digit backwards and turned round once whole: one cut at the
//! limit stays backwards (`%#1023x` of 5 is `5x0` and 1021 spaces). There
//! is no floating point (wsprintf has none). All measured; compared with
//! Windows by `win/tests/c/wsprint.c`.
//!
//! The variadic entries are assembly trampolines (lib.rs) that hand the
//! arguments to the `wv` forms as a `va_list`: every argument in an 8-byte
//! slot.

use crate::sys::{to_ansi, to_wide, wide_z, bytes_z};
use alloc::vec::Vec;

/// Characters written at most, the NUL not included (measured).
const LIMIT: usize = 1024;

struct Args(*const u64);

impl Args {
    /// The next argument's slot.
    ///
    /// # Safety
    /// The caller passed that many arguments.
    unsafe fn next(&mut self) -> u64 {
        // SAFETY: as the caller promises; slots are 8 bytes apart.
        unsafe {
            let v = self.0.read_unaligned();
            self.0 = self.0.add(1);
            v
        }
    }
}

/// Formats `fmt` (as UTF-16 units: the A form's bytes widened one to one)
/// into UTF-16 units (the A form's narrowed one to one afterwards).
///
/// # Safety
/// `args` holds what the format asks for.
unsafe fn format(fmt: &[u16], args: &mut Args, wide: bool) -> Vec<u16> {
    let mut out: Vec<u16> = Vec::new();
    let mut i = 0;
    let at = |i: usize| fmt.get(i).copied().unwrap_or(0);
    let digit = |c: u16| (b'0' as u16..=b'9' as u16).contains(&c);
    while i < fmt.len() {
        let c = fmt[i];
        if c != b'%' as u16 {
            out.push(c);
            i += 1;
            continue;
        }
        i += 1;
        if at(i) == b'%' as u16 {
            out.push(c);
            i += 1;
            continue;
        }
        let (mut left, mut alt) = (false, false);
        // `-` and `#` in any order, then `0` (a `-` or `#` after it is
        // the type, measured: `%0-6x` is `-6x`).
        loop {
            match at(i) {
                0x2D => left = true, // -
                0x23 => alt = true,  // #
                _ => break,
            }
            i += 1;
        }
        let zero = at(i) == b'0' as u16;
        let mut width = 0u32;
        while digit(at(i)) {
            width = width.wrapping_mul(10).wrapping_add(u32::from(at(i) - b'0' as u16));
            i += 1;
        }
        let mut precision: Option<usize> = None;
        if at(i) == b'.' as u16 {
            i += 1;
            let mut p = 0u32;
            while digit(at(i)) {
                p = p.wrapping_mul(10).wrapping_add(u32::from(at(i) - b'0' as u16));
                i += 1;
            }
            precision = if (p as i32) < 0 { None } else { Some(p as usize) };
        }
        // The padding a field of `len` characters gets.
        let pad = |len: usize| -> usize {
            let n = width.wrapping_sub(len as u32) as i32;
            if n > 0 { n as usize } else { 0 }
        };
        // Size: h, l, I64.
        let (mut short, mut long, mut big) = (false, false, false);
        match at(i) {
            0x68 => {
                short = true;
                i += 1;
            }
            0x6C => {
                long = true;
                i += 1;
            }
            0x49 if at(i + 1) == b'6' as u16 && at(i + 2) == b'4' as u16 => {
                big = true;
                i += 3;
            }
            _ => {}
        }
        let ty = at(i);
        if ty == 0 {
            break;
        }
        i += 1;
        let mut body: Vec<u16> = Vec::new();
        // A character past ASCII is no type (and must not pass as one by
        // its low byte).
        match if ty < 0x80 { ty as u8 } else { 0 } {
            b'c' | b'C' => {
                // SAFETY: the caller's argument.
                let v = unsafe { args.next() };
                // h: a byte, l: a UTF-16 unit; else the own kind for `c`, the
                // other for `C`.
                let as_wide = if short { false } else if long { true } else { (ty == b'c' as u16) == wide };
                if as_wide {
                    let ch = v as u16;
                    if wide {
                        body.push(ch);
                    } else {
                        body.extend(to_ansi(&[ch]).iter().map(|&b| u16::from(b)));
                    }
                } else {
                    let ch = v as u8;
                    if wide {
                        body.extend(to_wide(&[ch]));
                    } else {
                        body.push(u16::from(ch));
                    }
                }
            }
            b's' | b'S' => {
                // SAFETY: the caller's argument.
                let p = unsafe { args.next() } as usize;
                let as_wide = if short { false } else if long { true } else { (ty == b's' as u16) == wide };
                let mut text: Vec<u16> = if p == 0 {
                    Vec::new()
                } else if as_wide {
                    // SAFETY: the caller's NUL-terminated string.
                    let s = unsafe { wide_z(p as *const u16) };
                    if wide { s.to_vec() } else { to_ansi(s).into_iter().map(u16::from).collect() }
                } else {
                    // SAFETY: the caller's NUL-terminated string.
                    let s = unsafe { bytes_z(p as *const u8) };
                    if wide { to_wide(s) } else { s.iter().map(|&b| u16::from(b)).collect() }
                };
                if let Some(p) = precision {
                    text.truncate(p);
                }
                body = text;
            }
            b'd' | b'i' | b'u' | b'x' | b'X' | b'p' => {
                // SAFETY: the caller's argument.
                let raw = unsafe { args.next() };
                let (neg, mag, radix, upper) = match ty as u8 {
                    b'd' | b'i' => {
                        let v: i64 = if big {
                            raw as i64
                        } else if short {
                            i64::from(raw as u16 as i16)
                        } else {
                            i64::from(raw as u32 as i32)
                        };
                        (v < 0, v.unsigned_abs(), 10, false)
                    }
                    b'u' => (false, if big { raw } else { u64::from(raw as u32) }, 10, false),
                    b'p' => (false, raw, 16, true),
                    _ => (false, if big { raw } else { u64::from(raw as u32) }, 16, ty == b'X' as u16),
                };
                // The digits, last first.
                let mut digits: Vec<u16> = Vec::new();
                let mut m = mag;
                while m > 0 {
                    let d = (m % radix) as u8;
                    digits.push(u16::from(if d < 10 { b'0' + d } else if upper { b'A' + d - 10 } else { b'a' + d - 10 }));
                    m /= radix;
                }
                let least = precision.unwrap_or(if ty == b'p' as u16 { 16 } else { 1 }).max(1);
                let zeros = least.saturating_sub(digits.len());
                // What goes before the digits, last first: the sign or `0x`.
                let mut before: Vec<u16> = Vec::new();
                if alt && radix == 16 && ty != b'p' as u16 {
                    before.extend([if upper { b'X' as u16 } else { b'x' as u16 }, b'0' as u16]);
                }
                if neg {
                    before.push(b'-' as u16);
                }
                let counted = digits.len() + zeros + usize::from(neg);
                let fill = pad(counted);
                let (zero_fill, space_fill) = if left {
                    (0, 0)
                } else if zero && precision.is_none() {
                    (fill, 0)
                } else {
                    (0, fill)
                };
                let field = digits.len().saturating_add(zeros).saturating_add(zero_fill).saturating_add(before.len()).saturating_add(space_fill);
                let room = LIMIT - out.len().min(LIMIT);
                let backwards = digits
                    .iter()
                    .copied()
                    .chain(core::iter::repeat_n(b'0' as u16, zeros.saturating_add(zero_fill)))
                    .chain(before.iter().copied())
                    .chain(core::iter::repeat_n(b' ' as u16, space_fill));
                let start = out.len();
                out.extend(backwards.take(room));
                if field <= room {
                    out[start..].reverse();
                }
                if left {
                    let n = fill.min(LIMIT - out.len().min(LIMIT));
                    out.extend(core::iter::repeat_n(b' ' as u16, n));
                }
                if out.len() >= LIMIT {
                    break;
                }
                continue;
            }
            _ => {
                // Not a type wsprintf knows: the character itself, with
                // no padding (measured).
                out.push(ty);
                if out.len() >= LIMIT {
                    break;
                }
                continue;
            }
        }
        // A string or a character: padded before it, or after it, with
        // zeros under `0` on either side, in order, as far as the limit
        // (`%-05s` of "ab" is "ab000", measured).
        let fill = pad(body.len());
        let room = |out: &Vec<u16>| LIMIT - out.len().min(LIMIT);
        let c = if zero { b'0' as u16 } else { b' ' as u16 };
        if !left {
            let n = fill.min(room(&out));
            out.extend(core::iter::repeat_n(c, n));
        }
        let n = body.len().min(room(&out));
        out.extend(&body[..n]);
        if left {
            let n = fill.min(room(&out));
            out.extend(core::iter::repeat_n(c, n));
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    out.truncate(LIMIT);
    out
}

/// # Safety
/// `out` has room for 1025 characters; `fmt` is NUL-terminated; `args`
/// holds what it asks for.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn wvsprintfW(out: *mut u16, fmt: *const u16, args: *const u64) -> i32 {
    if out.is_null() || fmt.is_null() {
        return -1;
    }
    // SAFETY: as the caller promises.
    let text = unsafe { format(wide_z(fmt), &mut Args(args), true) };
    // SAFETY: room for 1025 units; the text is at most 1024.
    unsafe {
        core::ptr::copy_nonoverlapping(text.as_ptr(), out, text.len());
        out.add(text.len()).write(0);
    }
    text.len() as i32
}

/// # Safety
/// As [`wvsprintfW`], in bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn wvsprintfA(out: *mut u8, fmt: *const u8, args: *const u64) -> i32 {
    if out.is_null() || fmt.is_null() {
        return -1;
    }
    // SAFETY: as the caller promises.
    let fmt: Vec<u16> = unsafe { bytes_z(fmt) }.iter().map(|&b| u16::from(b)).collect();
    // SAFETY: as the caller promises.
    let text = unsafe { format(&fmt, &mut Args(args), false) };
    // SAFETY: room for 1025 bytes; the text is at most 1024.
    unsafe {
        for (k, &u) in text.iter().enumerate() {
            out.add(k).write(u as u8);
        }
        out.add(text.len()).write(0);
    }
    text.len() as i32
}
