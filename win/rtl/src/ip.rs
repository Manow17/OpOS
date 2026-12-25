//! IP addresses and their text (`RtlIpv4StringToAddress`,
//! `RtlIpv6AddressToString` and friends), of narrow or wide characters.
//!
//! Measured on Windows 11 (k32ip.c):
//! * An address ends where nothing more of it can follow; only the functions
//!   that read a port too want the text to end there.
//! * Loosely read, an IPv4 address has one to four parts, the last one
//!   filling the rest, in decimal, octal (`0`) or hexadecimal (`0x`);
//!   strictly it has four decimal ones without leading zeros.
//! * A port may be octal or hexadecimal too. After an IPv4 address it needs a
//!   digit behind the `0` or `0x`, so `:0` is refused and `:00` is not.

#[cfg(test)]
mod tests;

use alloc::vec::Vec;
use core::fmt::Write;

/// The character at `at`, a NUL past the end.
fn char_at<C: Copy + Into<u32>>(s: &[C], at: usize) -> char {
    s.get(at).and_then(|&c| char::from_u32(c.into())).unwrap_or('\0')
}

/// Reads an IPv4 address: it, and where it ends; or where it is wrong.
pub fn parse_v4<C: Copy + Into<u32>>(s: &[C], strict: bool) -> Result<([u8; 4], usize), usize> {
    let mut parts = [0u32; 4];
    let mut n = 0;
    let mut at = 0;
    loop {
        let (mut base, mut any) = (10, false);
        if char_at(s, at) == '0' {
            at += 1;
            any = true;
            if matches!(char_at(s, at), 'x' | 'X') {
                at += 1;
                (base, any) = (16, false);
            } else if char_at(s, at).is_ascii_digit() {
                base = 8;
            }
            if strict && base != 10 {
                return Err(at);
            }
        }
        let mut value = 0u32;
        while char_at(s, at).is_digit(base.max(10)) {
            let digit = char_at(s, at).to_digit(base).ok_or(at)?;
            value = value.checked_mul(base).and_then(|v| v.checked_add(digit)).ok_or(at)?;
            any = true;
            at += 1;
        }
        let dot = char_at(s, at) == '.';
        if !any {
            return Err(at + usize::from(dot));
        }
        parts[n] = value;
        n += 1;
        if !dot {
            break;
        }
        if n == 4 {
            return Err(at);
        }
        at += 1;
    }
    // The last part fills what the others leave.
    let (last, before) = (parts[n - 1], &parts[..n - 1]);
    if strict && n != 4 || before.iter().any(|&v| v > 0xFF) || u64::from(last) >= 1 << (8 * (5 - n)) {
        return Err(at);
    }
    let address = before.iter().enumerate().fold(last, |a, (i, v)| a | v << (24 - 8 * i));
    Ok((address.to_be_bytes(), at))
}

/// The IPv4 address at `at` that ends an IPv6 one: four decimal parts of at
/// most three digits.
fn parse_embedded<C: Copy + Into<u32>>(s: &[C], mut at: usize) -> Result<([u8; 4], usize), usize> {
    let mut address = [0; 4];
    for (i, part) in address.iter_mut().enumerate() {
        if i > 0 {
            if char_at(s, at) != '.' {
                return Err(at);
            }
            at += 1;
        }
        let digits = (at..).map(|i| char_at(s, i)).map_while(|c| c.to_digit(10));
        let (count, value) = digits.take(4).fold((0, 0), |(n, v), d| (n + 1, v * 10 + d));
        at += count;
        *part = u8::try_from(value).ok().filter(|_| (1..=3).contains(&count)).ok_or(at)?;
    }
    Ok((address, at))
}

/// The word at `at`, as Windows's strtoul reads it: behind `0x` too, though
/// the address ends in front of the `x`, and with the largest u32 for more.
fn hex_word<C: Copy + Into<u32>>(s: &[C], at: usize) -> u16 {
    let start = if char_at(s, at) == '0' && matches!(char_at(s, at + 1), 'x' | 'X') { at + 2 } else { at };
    let digits = (start..).map_while(|i| char_at(s, i).to_digit(16));
    let value = digits.fold(0u32, |v, digit| v.checked_mul(16).map_or(u32::MAX, |v| v | digit));
    value as u16
}

/// Reads an IPv6 address (without a scope): it, and where it ends; or where
/// it is wrong.
pub fn parse_v6<C: Copy + Into<u32>>(s: &[C]) -> Result<([u8; 16], usize), usize> {
    let pair = |at: usize| char_at(s, at) == ':' && char_at(s, at + 1) == ':';
    let mut words = [0u16; 8];
    let mut n = 0;
    // Before which word the zeros that `::` stands for are.
    let mut gap = pair(0).then_some(0);
    let mut at = if gap.is_some() { 2 } else { 0 };
    loop {
        // `::` stands for one word at least.
        let most = if gap.is_some() { 7 } else { 8 };
        let digits = (at..).take_while(|&i| char_at(s, i).is_ascii_hexdigit()).count();
        if gap == Some(n) && (digits == 0 || n == most) {
            break;
        }
        let decimal = (at..at + digits).all(|i| char_at(s, i).is_ascii_digit());
        if digits != 0 && decimal && char_at(s, at + digits) == '.' && n + 2 <= most {
            let ([a, b, c, d], end) = parse_embedded(s, at)?;
            words[n] = u16::from_be_bytes([a, b]);
            words[n + 1] = u16::from_be_bytes([c, d]);
            n += 2;
            at = end;
            break;
        }
        if !(1..=4).contains(&digits) {
            return Err(at + digits);
        }
        words[n] = hex_word(s, at);
        n += 1;
        at += digits;
        if pair(at) && gap.is_none() && n < 8 {
            gap = Some(n);
            at += 2;
        } else if char_at(s, at) == ':' && !pair(at) && n < most {
            at += 1;
        } else {
            break;
        }
    }
    match gap {
        Some(gap) => {
            words.copy_within(gap..n, 8 - (n - gap));
            words[gap..8 - (n - gap)].fill(0);
        }
        None if n == 8 => {}
        None => return Err(at),
    }
    let mut address = [0; 16];
    for (bytes, word) in address.chunks_exact_mut(2).zip(words) {
        bytes.copy_from_slice(&word.to_be_bytes());
    }
    Ok((address, at))
}

/// Reads the port that is the rest of `s`, and whether it had a digit behind
/// the mark of its base.
fn parse_port<C: Copy + Into<u32>>(s: &[C]) -> Option<(u16, bool)> {
    let (base, mark) = match (char_at(s, 0), char_at(s, 1)) {
        ('0', 'x' | 'X') => (16, 2),
        ('0', _) => (8, 1),
        _ => (10, 0),
    };
    let digits = &s[mark..];
    let port = (0..digits.len()).try_fold(0u16, |v, i| v.checked_mul(base)?.checked_add(char_at(digits, i).to_digit(base.into())? as u16))?;
    Some((port, !digits.is_empty()))
}

/// Reads an IPv4 address with or without a port (else 0). When the address
/// alone is right it is given with None.
pub fn parse_v4_port<C: Copy + Into<u32>>(s: &[C], strict: bool) -> Option<([u8; 4], Option<u16>)> {
    let (address, end) = parse_v4(s, strict).ok()?;
    let port = match char_at(s, end) {
        _ if end == s.len() => Some(0),
        ':' => parse_port(&s[end + 1..]).and_then(|(port, any)| any.then_some(port)),
        _ => None,
    };
    Some((address, port))
}

/// Reads `address`, `address%scope` or `[address%scope]:port`: the address,
/// the scope and the port (0 for what is not there).
pub fn parse_v6_port<C: Copy + Into<u32>>(s: &[C]) -> Option<([u8; 16], u32, u16)> {
    let bracket = char_at(s, 0) == '[';
    let s = if bracket { &s[1..] } else { s };
    let (address, mut at) = parse_v6(s).ok()?;
    let mut scope = 0u32;
    if char_at(s, at) == '%' {
        at += 1;
        let start = at;
        while let Some(digit) = char_at(s, at).to_digit(10) {
            scope = scope.checked_mul(10)?.checked_add(digit)?;
            at += 1;
        }
        if at == start {
            return None;
        }
    }
    if bracket {
        if char_at(s, at) != ']' {
            return None;
        }
        at += 1;
        if char_at(s, at) == ':' {
            return Some((address, scope, parse_port(&s[at + 1..])?.0));
        }
    }
    (at == s.len()).then_some((address, scope, 0))
}

/// Text put together in ASCII.
struct Text(Vec<u8>);

impl Write for Text {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        self.0.extend_from_slice(s.as_bytes());
        Ok(())
    }
}

/// Appends an IPv4 address.
fn put_v4(t: &mut Text, [a, b, c, d]: [u8; 4]) {
    // (Writing to a Text does not fail.)
    let _ = write!(t, "{a}.{b}.{c}.{d}");
}

/// The text of an IPv4 address, with its port unless that is 0.
pub fn format_v4(address: [u8; 4], port: u16) -> Vec<u8> {
    let mut t = Text(Vec::new());
    put_v4(&mut t, address);
    if port != 0 {
        let _ = write!(t, ":{port}");
    }
    t.0
}

/// Whether the last two words are written as an IPv4 address: compatible,
/// mapped and translated addresses, and those of ISATAP.
fn ends_in_v4(w: &[u16; 8]) -> bool {
    let known = matches!(w[..6], [0, 0, 0, 0, 0, 0 | 0xFFFF] | [0, 0, 0, 0, 0xFFFF, 0]) && w[6] != 0;
    known || w[4] & 0xFDFF == 0 && w[5] == 0x5EFE
}

/// The text of an IPv6 address: the first longest run of zero words, if there
/// are two or more, becomes `::`. The scope and the port are written unless
/// they are 0.
pub fn format_v6(address: &[u8; 16], scope: u32, port: u16) -> Vec<u8> {
    let w: [u16; 8] = core::array::from_fn(|i| u16::from_be_bytes([address[2 * i], address[2 * i + 1]]));
    let count = if ends_in_v4(&w) { 6 } else { 8 };
    let run = |from: usize| w[from..count].iter().take_while(|&&v| v == 0).count();
    let (gap, length) = (0..count).map(|i| (i, run(i))).fold((0, 0), |best, next| if next.1 > best.1 { next } else { best });
    let (gap, length) = if length < 2 { (count, 0) } else { (gap, length) };
    let mut t = Text(Vec::new());
    if port != 0 {
        let _ = t.write_str("[");
    }
    for (i, word) in w.iter().enumerate().take(count) {
        if i == gap {
            let _ = t.write_str("::");
        }
        if (gap..gap + length).contains(&i) {
            continue;
        }
        if i != 0 && i != gap + length {
            let _ = t.write_str(":");
        }
        let _ = write!(t, "{word:x}");
    }
    if count == 6 {
        if gap + length != 6 || length == 0 {
            let _ = t.write_str(":");
        }
        put_v4(&mut t, [address[12], address[13], address[14], address[15]]);
    }
    if scope != 0 {
        let _ = write!(t, "%{scope}");
    }
    if port != 0 {
        let _ = write!(t, "]:{port}");
    }
    t.0
}
