//! Splitting a command line into `argv`, as the Microsoft C runtimes do.
//!
//! The program name (the first word) ends at the first space or tab
//! outside double quotes; quotes are removed and backslashes are taken
//! literally. In the arguments after it:
//!
//! * spaces and tabs outside quotes separate arguments;
//! * `2n` backslashes before a `"` become `n` backslashes and the quote
//!   opens or closes a quoted part; `2n + 1` backslashes before a `"`
//!   become `n` backslashes and a literal `"`;
//! * inside a quoted part, `""` is a literal `"`; UCRT goes on with the
//!   quoted part, msvcrt ends it (the rule of Microsoft's runtimes before
//!   2008);
//! * backslashes not before a `"` are literal.
//!
//! The same rules serve narrow (`u8`) and wide (`u16`) command lines.

use alloc::vec::Vec;

const SPACE: u16 = b' ' as u16;
const TAB: u16 = b'\t' as u16;
const QUOTE: u16 = b'"' as u16;
const BACKSLASH: u16 = b'\\' as u16;

/// Splits `line` (without its terminator) into arguments, by UCRT's rules
/// or msvcrt's.
pub fn split<C: Copy + Into<u32> + From<u8>>(line: &[C], ucrt: bool) -> Vec<Vec<C>> {
    let get = |i: usize| -> u16 { line.get(i).map_or(0, |&c| c.into() as u16) };
    let unit = |i: usize| line[i];
    let mut args = Vec::new();
    let mut i = 0;

    // The program name.
    let mut name = Vec::new();
    let mut quoted = false;
    while i < line.len() {
        let c = get(i);
        if c == 0 {
            break;
        }
        if c == QUOTE {
            quoted = !quoted;
        } else if !quoted && (c == SPACE || c == TAB) {
            break;
        } else {
            name.push(unit(i));
        }
        i += 1;
    }
    args.push(name);

    loop {
        while get(i) == SPACE || get(i) == TAB {
            i += 1;
        }
        if i >= line.len() || get(i) == 0 {
            break;
        }
        let mut arg = Vec::new();
        let mut quoted = false;
        loop {
            let mut slashes = 0;
            while get(i) == BACKSLASH {
                slashes += 1;
                i += 1;
            }
            let mut copy = true;
            if get(i) == QUOTE {
                if slashes % 2 == 0 {
                    if quoted && get(i + 1) == QUOTE {
                        // `""` inside quotes: a literal quote.
                        i += 1;
                        if !ucrt {
                            quoted = false;
                        }
                    } else {
                        copy = false;
                        quoted = !quoted;
                    }
                }
                slashes /= 2;
            }
            arg.extend(core::iter::repeat_n(C::from(b'\\'), slashes));
            let c = get(i);
            if i >= line.len() || c == 0 || (!quoted && (c == SPACE || c == TAB)) {
                break;
            }
            if copy {
                arg.push(unit(i));
            }
            i += 1;
        }
        args.push(arg);
    }
    args
}

#[cfg(test)]
mod tests;
