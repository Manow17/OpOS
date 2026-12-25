//! Domain names with letters beyond ASCII: IdnToAscii and IdnToUnicode.
//!
//! A label with such letters is written as `xn--` and its Punycode (RFC
//! 3492). Measured on Windows: a name of ASCII only stays as it is; in any
//! other all letters become small ones first, `ß` is `ss`, width forms and
//! ligatures are the plain letters, marks join their letters, and what is
//! invisible goes. Windows also refuses characters that its Unicode version
//! does not know; here every character is known.

use super::{fold, lower};
use alloc::vec::Vec;

/// The most characters a label and a whole name have.
const MAX_LABEL: usize = 63;
const MAX_NAME: usize = 255;
const DOT: u32 = b'.' as u32;
const PREFIX: [u32; 4] = [b'x' as u32, b'n' as u32, b'-' as u32, b'-' as u32];

/// The parameters of Punycode, as the RFC names them.
mod punycode {
    pub const BASE: u32 = 36;
    pub const T_MIN: u32 = 1;
    pub const T_MAX: u32 = 26;
    pub const SKEW: u32 = 38;
    pub const DAMP: u32 = 700;
    pub const INITIAL_BIAS: u32 = 72;
    pub const INITIAL_N: u32 = 0x80;
}
use punycode::*;

fn is_ascii(c: u32) -> bool {
    c < 0x80
}

/// The bias after a difference among `points` characters.
fn adapt(difference: u32, points: u32, first: bool) -> u32 {
    let mut d = difference / if first { DAMP } else { 2 };
    d += d / points;
    let mut k = 0;
    while d > (BASE - T_MIN) * T_MAX / 2 {
        d /= BASE - T_MIN;
        k += BASE;
    }
    k + (BASE - T_MIN + 1) * d / (d + SKEW)
}

/// The threshold of the digit at `k`.
fn threshold(k: u32, bias: u32) -> u32 {
    k.saturating_sub(bias).clamp(T_MIN, T_MAX)
}

fn encode(label: &[u32]) -> Option<Vec<u32>> {
    let digit = |d: u32| if d < 26 { u32::from(b'a') + d } else { u32::from(b'0') + d - 26 };
    let mut out: Vec<u32> = label.iter().copied().filter(|&c| is_ascii(c)).collect();
    let basic = out.len() as u32;
    if basic > 0 {
        out.push(u32::from(b'-'));
    }
    let (mut n, mut delta, mut bias, mut done) = (INITIAL_N, 0u32, INITIAL_BIAS, basic);
    while (done as usize) < label.len() {
        let next = label.iter().copied().filter(|&c| c >= n).min()?;
        delta = delta.checked_add((next - n).checked_mul(done + 1)?)?;
        n = next;
        for &c in label {
            if c < n {
                delta = delta.checked_add(1)?;
            }
            if c != n {
                continue;
            }
            let (mut q, mut k) = (delta, BASE);
            loop {
                let t = threshold(k, bias);
                if q < t {
                    break;
                }
                out.push(digit(t + (q - t) % (BASE - t)));
                q = (q - t) / (BASE - t);
                k += BASE;
            }
            out.push(digit(q));
            bias = adapt(delta, done + 1, done == basic);
            delta = 0;
            done += 1;
        }
        delta = delta.checked_add(1)?;
        n += 1;
    }
    Some(out)
}

fn decode(text: &[u32]) -> Option<Vec<u32>> {
    let digit = |c: u32| char::from_u32(c)?.to_digit(BASE).map(|d| if d >= 10 { d - 10 } else { d + 26 });
    let dash = text.iter().rposition(|&c| c == u32::from(b'-'));
    let (mut out, rest) = match dash {
        Some(at) => (text[..at].to_vec(), &text[at + 1..]),
        None => (Vec::new(), text),
    };
    if rest.is_empty() {
        return None;
    }
    let (mut n, mut i, mut bias) = (INITIAL_N, 0u32, INITIAL_BIAS);
    let mut digits = rest.iter().copied().peekable();
    while digits.peek().is_some() {
        let (before, mut weight, mut k) = (i, 1u32, BASE);
        loop {
            let d = digit(digits.next()?)?;
            i = i.checked_add(d.checked_mul(weight)?)?;
            let t = threshold(k, bias);
            if d < t {
                break;
            }
            weight = weight.checked_mul(BASE - t)?;
            k += BASE;
        }
        let points = out.len() as u32 + 1;
        bias = adapt(i - before, points, before == 0);
        n = n.checked_add(i / points)?;
        i %= points;
        char::from_u32(n)?;
        out.insert(i as usize, n);
        i += 1;
    }
    Some(out)
}

/// The characters of UTF-16; None with half a pair.
fn characters(s: &[u16]) -> Option<Vec<u32>> {
    char::decode_utf16(s.iter().copied()).map(|c| c.ok().map(u32::from)).collect()
}

fn units(s: &[u32]) -> Vec<u16> {
    let mut out = Vec::with_capacity(s.len());
    for c in s.iter().filter_map(|&c| char::from_u32(c)) {
        out.extend_from_slice(c.encode_utf16(&mut [0; 2]));
    }
    out
}

/// The name with its letters folded, for a name that is not ASCII.
fn prepared(name: &[u16]) -> Vec<u16> {
    let mut small = Vec::with_capacity(name.len());
    for &c in name {
        match c {
            // Soft hyphen, joiners, variation selectors, byte order mark.
            0x00AD | 0x200B..=0x200D | 0x2060 | 0xFE00..=0xFE0F | 0xFEFF => {}
            // The dots of Chinese and Japanese.
            0x3002 | 0xFF0E | 0xFF61 => small.push(u16::from(b'.')),
            0x00DF | 0x1E9E => small.extend([u16::from(b's'); 2]),
            0x0130 => small.extend([u16::from(b'i'), 0x0307]),
            0x03C2 => small.push(0x03C3),
            _ => small.push(c),
        }
    }
    let small: Vec<u16> = fold::fold_compatible(&small).into_iter().map(lower).collect();
    fold::compose(&small)
}

/// Whether a character may stand in a name; of ASCII with `strict` (the
/// rules of RFC 952) only letters, digits and hyphens may.
fn allowed(c: u32, strict: bool) -> bool {
    match c as u8 {
        _ if c >= 0xA0 => true,
        0x00..=0x1F | 0x7F..=0x9F => false,
        b => !strict || b.is_ascii_alphanumeric() || b == b'-',
    }
}

/// Applies `f` to each label of `name`; the last may be empty, if it is not
/// the only one.
fn by_labels(name: &[u32], mut f: impl FnMut(&[u32]) -> Option<Vec<u32>>) -> Option<Vec<u32>> {
    let labels: Vec<&[u32]> = name.split(|&c| c == DOT).collect();
    let mut out = Vec::new();
    for (i, label) in labels.iter().enumerate() {
        if i > 0 {
            out.push(DOT);
        }
        if !label.is_empty() {
            out.extend(f(label)?);
        } else if i == 0 || i + 1 < labels.len() {
            return None;
        }
    }
    (units(&out).len() <= MAX_NAME).then_some(out)
}

fn has_prefix(label: &[u32]) -> bool {
    label.len() >= 4 && label[..4].iter().zip(PREFIX).all(|(&c, p)| c == p || is_ascii(c) && c | 0x20 == p)
}

/// The name in ASCII; None if it is no name.
pub fn to_ascii(name: &[u16], strict: bool) -> Option<Vec<u16>> {
    let whole = if name.iter().all(|&c| c < 0x80) { characters(name)? } else { characters(&prepared(name))? };
    let ascii = by_labels(&whole, |label| {
        let hyphen = Some(&u32::from(b'-'));
        if !label.iter().all(|&c| allowed(c, strict)) || strict && (label.first() == hyphen || label.last() == hyphen) {
            return None;
        }
        let out = if label.iter().all(|&c| is_ascii(c)) {
            label.to_vec()
        } else if has_prefix(label) {
            return None;
        } else {
            [&PREFIX[..], &encode(label)?].concat()
        };
        (out.len() <= MAX_LABEL).then_some(out)
    })?;
    Some(units(&ascii))
}

/// The name that `name`, in ASCII, stands for; None if it is none.
pub fn to_unicode(name: &[u16], strict: bool) -> Option<Vec<u16>> {
    if !name.iter().all(|&c| c < 0x80) {
        return None;
    }
    // The name itself must be a good one.
    let whole = characters(&to_ascii(name, strict)?)?;
    let out = by_labels(&whole, |label| {
        if !has_prefix(label) {
            return Some(label.to_vec());
        }
        let small: Vec<u32> = label[4..].iter().map(|&c| char::from_u32(c).map_or(c, |c| c.to_ascii_lowercase().into())).collect();
        let plain = decode(&small)?;
        // Only what the name would be written as.
        (to_ascii(&units(&plain), strict)? == units(&[&PREFIX[..], &small].concat())).then_some(plain)
    })?;
    Some(units(&out))
}

#[cfg(test)]
mod tests {
    use super::{to_ascii, to_unicode};
    use std::string::String;

    fn ascii(s: &str) -> Option<String> {
        let wide: Vec<u16> = s.encode_utf16().collect();
        to_ascii(&wide, false).map(|v| String::from_utf16(&v).unwrap())
    }

    fn unicode(s: &str) -> Option<String> {
        let wide: Vec<u16> = s.encode_utf16().collect();
        to_unicode(&wide, false).map(|v| String::from_utf16(&v).unwrap())
    }

    /// What Windows's IdnToAscii gave.
    #[test]
    fn names_in_ascii() {
        let same = |s: &str| assert_eq!(ascii(s).as_deref(), Some(s));
        ["a.b.", "-a.b", "a b", "EXAMPLE.com", "xn--a", "a%b"].into_iter().for_each(same);
        for (from, to) in [
            ("bücher.de", "xn--bcher-kva.de"),
            ("ÉCOLE.FR", "xn--cole-9oa.fr"),
            ("ab\u{3002}cd", "ab.cd"),
            ("straße", "strasse"),
            ("e\u{301}", "xn--9ca"),
            ("\u{FF41}\u{FF42}", "ab"),
            ("\u{1F600}", "xn--e28h"),
            ("a\u{AD}é", "xn--a-bga"),
            ("ασς", "xn--mxa0ba"),
            ("İ", "xn--i-9bb"),
            ("é b", "xn-- b-9ia"),
            ("é-", "xn----9fa"),
            ("אב", "xn--4dbc"),
        ] {
            assert_eq!(ascii(from).as_deref(), Some(to), "{from}");
        }
        for bad in ["", ".", ".a", "a..b", "a\u{1}", "\u{AD}", "xn--é"] {
            assert_eq!(ascii(bad), None, "{bad:?}");
        }
        assert_eq!(ascii(&"a".repeat(64)), None);
        assert!(to_ascii(&[u16::from(b'_')], true).is_none() && to_ascii(&[u16::from(b'-')], true).is_none());
    }

    #[test]
    fn names_from_ascii() {
        for (from, to) in [("xn--bcher-kva.DE", "bücher.DE"), ("XN--BCHER-KVA", "bücher"), ("Plain", "Plain"), ("xn--e28h", "\u{1F600}"), ("a.", "a.")] {
            assert_eq!(unicode(from).as_deref(), Some(to), "{from}");
        }
        for bad in ["", "a..b", "xn--", "xn--a", "xn--abc-", "bücher"] {
            assert_eq!(unicode(bad), None, "{bad:?}");
        }
    }
}
