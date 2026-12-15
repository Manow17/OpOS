//! Byte order and address text: `htons` and the others, `inet_addr`,
//! `inet_ntoa`, `inet_pton`, `inet_ntop` and their UTF-16 forms. None of
//! them needs WSAStartup (measured). The rules are Windows's, as
//! `win/tests/c/sockconv.c` measured them:
//!
//! * `inet_addr` takes BSD's forms: one to four parts, each decimal, octal
//!   (a leading 0) or hexadecimal (0x), the last part filling the bytes
//!   left; a space or tab ends the address (what follows is ignored);
//!   anything else that is not a dot, a part over its range or a value
//!   over 32 bits gives INADDR_NONE. A string that is a single space is
//!   0.0.0.0. It never sets an error.
//! * `inet_pton` takes only dotted decimal for IPv4 (four parts, no
//!   leading zeros), and RFC 4291's forms for IPv6 (one "::", groups of one
//!   to four hex digits, an IPv4 address at the end); no scope, no
//!   spaces. A malformed address returns 0 and sets no error.
//! * `inet_ntop` writes RFC 5952's form (lower case, the first longest
//!   run of two or more zero groups compressed) with an IPv4 part for
//!   the IPv4-compatible (::a.b.c.d, but not ::0.0.x.y), the mapped
//!   (::ffff:a.b.c.d) and the translated (::ffff:0:a.b.c.d) addresses; a
//!   buffer shorter than the text and its NUL is WSAEINVAL.

use super::{set_error, wsa};

const INADDR_NONE: u32 = 0xFFFF_FFFF;

#[unsafe(no_mangle)]
pub extern "system" fn htons(v: u16) -> u16 {
    v.swap_bytes()
}

#[unsafe(no_mangle)]
pub extern "system" fn ntohs(v: u16) -> u16 {
    v.swap_bytes()
}

#[unsafe(no_mangle)]
pub extern "system" fn htonl(v: u32) -> u32 {
    v.swap_bytes()
}

#[unsafe(no_mangle)]
pub extern "system" fn ntohl(v: u32) -> u32 {
    v.swap_bytes()
}

/// The NUL-terminated string at `p`.
///
/// # Safety
/// `p` is a readable NUL-terminated string.
unsafe fn cstr<'a>(p: *const u8) -> &'a [u8] {
    let mut n = 0;
    // SAFETY: the caller's string ends with a NUL.
    unsafe {
        while *p.add(n) != 0 {
            n += 1;
        }
        core::slice::from_raw_parts(p, n)
    }
}

fn is_space(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\n' | b'\r' | 0x0B | 0x0C)
}

/// One part of a BSD address: its value and the bytes it took.
fn part(s: &[u8]) -> Option<(u64, usize)> {
    let (radix, start) = match s {
        [b'0', b'x' | b'X', ..] => (16, 2),
        [b'0', ..] => (8, 1),
        _ => (10, 0),
    };
    let mut v: u64 = 0;
    let mut k = start;
    while k < s.len() {
        let d = match s[k] {
            c @ b'0'..=b'9' => u64::from(c - b'0'),
            c @ b'a'..=b'f' => u64::from(c - b'a') + 10,
            c @ b'A'..=b'F' => u64::from(c - b'A') + 10,
            _ => break,
        };
        if d >= radix {
            // An 8 or 9 in an octal part, a letter in a decimal one.
            if radix == 8 && d < 10 {
                return None;
            }
            break;
        }
        v = v * radix + d;
        if v > u64::from(u32::MAX) {
            return None;
        }
        k += 1;
    }
    // "0x" alone, or no digit.
    if k == start && radix != 8 {
        return None;
    }
    Some((v, k))
}

/// inet_addr's parse.
pub fn parse_bsd(s: &[u8]) -> u32 {
    if s == b" " {
        return 0;
    }
    let mut parts = [0u64; 4];
    let mut n = 0;
    let mut at = 0;
    loop {
        if n == 4 {
            return INADDR_NONE;
        }
        let Some((v, len)) = part(&s[at..]) else { return INADDR_NONE };
        parts[n] = v;
        n += 1;
        at += len;
        match s.get(at) {
            Some(b'.') => at += 1,
            None => break,
            Some(&c) if is_space(c) => break,
            Some(_) => return INADDR_NONE,
        }
    }
    let max_last: u64 = match n {
        1 => 0xFFFF_FFFF,
        2 => 0xFF_FFFF,
        3 => 0xFFFF,
        _ => 0xFF,
    };
    if parts[..n - 1].iter().any(|&p| p > 0xFF) || parts[n - 1] > max_last {
        return INADDR_NONE;
    }
    let mut v = parts[n - 1] as u32;
    for (k, &p) in parts[..n - 1].iter().enumerate() {
        v |= (p as u32) << (24 - 8 * k);
    }
    v.to_be()
}

/// # Safety
/// `cp` is NULL or a NUL-terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn inet_addr(cp: *const u8) -> u32 {
    if cp.is_null() {
        return INADDR_NONE;
    }
    // SAFETY: the caller's string.
    parse_bsd(unsafe { cstr(cp) })
}

/// inet_ntoa's buffer (Windows keeps one for each thread; one call's
/// result lasts until the next call).
static mut NTOA: [u8; 16] = [0; 16];

/// Writes `v` (network order) as dotted decimal; returns the length.
fn dotted(a: [u8; 4], out: &mut [u8; 16]) -> usize {
    let mut n = 0;
    for (k, &b) in a.iter().enumerate() {
        if k > 0 {
            out[n] = b'.';
            n += 1;
        }
        if b >= 100 {
            out[n] = b'0' + b / 100;
            n += 1;
        }
        if b >= 10 {
            out[n] = b'0' + b / 10 % 10;
            n += 1;
        }
        out[n] = b'0' + b % 10;
        n += 1;
    }
    n
}

#[unsafe(no_mangle)]
pub extern "system" fn inet_ntoa(a: u32) -> *const u8 {
    let mut t = [0u8; 16];
    let n = dotted(a.to_ne_bytes(), &mut t);
    t[n] = 0;
    // SAFETY: the buffer is only written here; Windows's is per thread,
    // and a program that converts on two threads at once gets one of the
    // two texts in both, never a torn one longer than 15 bytes.
    unsafe {
        let p = &raw mut NTOA;
        (*p) = t;
        (*p).as_ptr()
    }
}

/// Strict dotted decimal (inet_pton's IPv4).
fn parse_v4(s: &[u8]) -> Option<[u8; 4]> {
    let mut out = [0u8; 4];
    let mut n = 0;
    let mut at = 0;
    loop {
        let start = at;
        let mut v: u32 = 0;
        while at < s.len() && s[at].is_ascii_digit() {
            v = v * 10 + u32::from(s[at] - b'0');
            if v > 255 {
                return None;
            }
            at += 1;
        }
        let digits = at - start;
        if digits == 0 || (digits > 1 && s[start] == b'0') {
            return None;
        }
        out[n] = v as u8;
        n += 1;
        if n == 4 {
            return (at == s.len()).then_some(out);
        }
        if s.get(at) != Some(&b'.') {
            return None;
        }
        at += 1;
    }
}

/// RFC 4291's text forms (inet_pton's IPv6).
fn parse_v6(s: &[u8]) -> Option<[u8; 16]> {
    let mut words = [0u16; 8];
    let mut n = 0;
    let mut gap: Option<usize> = None;
    let mut at = 0;
    if s.starts_with(b"::") {
        gap = Some(0);
        at = 2;
        if at == s.len() {
            return Some([0; 16]);
        }
    } else if s.first() == Some(&b':') {
        return None;
    }
    loop {
        // An IPv4 address ends it.
        let rest = &s[at..];
        let digits = rest.iter().take_while(|c| c.is_ascii_hexdigit()).count();
        if rest.get(digits) == Some(&b'.') {
            if n > 6 {
                return None;
            }
            let v4 = parse_v4(rest)?;
            words[n] = u16::from_be_bytes([v4[0], v4[1]]);
            words[n + 1] = u16::from_be_bytes([v4[2], v4[3]]);
            n += 2;
            break;
        }
        if digits == 0 || digits > 4 || n == 8 {
            return None;
        }
        let mut v = 0u16;
        for &c in &rest[..digits] {
            v = v * 16 + (c as char).to_digit(16).unwrap_or(0) as u16;
        }
        words[n] = v;
        n += 1;
        at += digits;
        if at == s.len() {
            break;
        }
        if s[at] != b':' {
            return None;
        }
        at += 1;
        if s.get(at) == Some(&b':') {
            if gap.is_some() {
                return None;
            }
            gap = Some(n);
            at += 1;
            if at == s.len() {
                break;
            }
        } else if at == s.len() {
            return None;
        }
    }
    let words = match gap {
        None if n == 8 => words,
        None => return None,
        Some(g) => {
            if n > 7 {
                return None;
            }
            let mut w = [0u16; 8];
            w[..g].copy_from_slice(&words[..g]);
            let tail = n - g;
            w[8 - tail..].copy_from_slice(&words[g..n]);
            w
        }
    };
    let mut out = [0u8; 16];
    for (k, w) in words.iter().enumerate() {
        out[2 * k..2 * k + 2].copy_from_slice(&w.to_be_bytes());
    }
    Some(out)
}

/// A small text buffer.
struct Text {
    b: [u8; 48],
    n: usize,
}

impl Text {
    fn push(&mut self, c: u8) {
        self.b[self.n] = c;
        self.n += 1;
    }

    fn hex(&mut self, v: u16) {
        let mut started = false;
        for k in (0..4).rev() {
            let d = (v >> (4 * k)) & 0xF;
            if d != 0 || started || k == 0 {
                started = true;
                self.push(b"0123456789abcdef"[d as usize]);
            }
        }
    }
}

/// RFC 5952's text for `a`.
fn format_v6(a: &[u8; 16]) -> Text {
    let mut w = [0u16; 8];
    for (k, x) in w.iter_mut().enumerate() {
        *x = u16::from_be_bytes([a[2 * k], a[2 * k + 1]]);
    }
    let v4 = w[6] != 0
        && (w[..6] == [0; 6] || (w[..5] == [0; 5] && w[5] == 0xFFFF) || (w[..4] == [0; 4] && w[4] == 0xFFFF && w[5] == 0));
    let groups = if v4 { 6 } else { 8 };
    // The first longest run of two or more zero groups.
    let (mut best, mut best_len) = (usize::MAX, 1);
    let mut k = 0;
    while k < groups {
        if w[k] == 0 {
            let start = k;
            while k < groups && w[k] == 0 {
                k += 1;
            }
            if k - start > best_len {
                best = start;
                best_len = k - start;
            }
        } else {
            k += 1;
        }
    }
    let mut t = Text { b: [0; 48], n: 0 };
    let mut k = 0;
    while k < groups {
        if k == best {
            t.push(b':');
            if k == 0 {
                t.push(b':');
            }
            k += best_len;
            if k == groups && v4 {
                // "::" then the IPv4 part.
            }
            continue;
        }
        t.hex(w[k]);
        if k + 1 < groups || v4 {
            t.push(b':');
        }
        k += 1;
    }
    if v4 {
        let mut d = [0u8; 16];
        let n = dotted([a[12], a[13], a[14], a[15]], &mut d);
        for &c in &d[..n] {
            t.push(c);
        }
    }
    t
}

const AF_INET: i32 = 2;
const AF_INET6: i32 = 23;

/// inet_pton on a byte string.
///
/// # Safety
/// `out` is NULL or writable for the family's address.
unsafe fn pton(family: i32, s: Option<&[u8]>, out: *mut u8) -> i32 {
    if family != AF_INET && family != AF_INET6 {
        set_error(wsa::WSAEAFNOSUPPORT);
        return -1;
    }
    let Some(s) = s.filter(|_| !out.is_null()) else {
        set_error(wsa::WSAEFAULT);
        return -1;
    };
    // SAFETY: the caller's buffer holds the family's address.
    unsafe {
        if family == AF_INET {
            match parse_v4(s) {
                Some(a) => core::ptr::copy_nonoverlapping(a.as_ptr(), out, 4),
                None => return 0,
            }
        } else {
            match parse_v6(s) {
                Some(a) => core::ptr::copy_nonoverlapping(a.as_ptr(), out, 16),
                None => return 0,
            }
        }
    }
    1
}

/// The text of the address at `src` (None for an unknown family, after
/// setting the error).
///
/// # Safety
/// `src` is readable for the family's address.
unsafe fn ntop(family: i32, src: *const u8) -> Option<Text> {
    match family {
        AF_INET => {
            let mut d = [0u8; 16];
            // SAFETY: four bytes, the caller's.
            let a = unsafe { [*src, *src.add(1), *src.add(2), *src.add(3)] };
            let n = dotted(a, &mut d);
            let mut t = Text { b: [0; 48], n: 0 };
            for &c in &d[..n] {
                t.push(c);
            }
            Some(t)
        }
        AF_INET6 => {
            let mut a = [0u8; 16];
            // SAFETY: sixteen bytes, the caller's.
            unsafe { core::ptr::copy_nonoverlapping(src, a.as_mut_ptr(), 16) };
            Some(format_v6(&a))
        }
        _ => {
            set_error(wsa::WSAEAFNOSUPPORT);
            None
        }
    }
}

/// # Safety
/// `src` is NULL or a NUL-terminated string; `dst` is NULL or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn inet_pton(family: i32, src: *const u8, dst: *mut u8) -> i32 {
    // SAFETY: the caller's string and buffer.
    unsafe { pton(family, (!src.is_null()).then(|| cstr(src)), dst) }
}

/// # Safety
/// As for [`inet_pton`], with a UTF-16 string.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn InetPtonW(family: i32, src: *const u16, dst: *mut u8) -> i32 {
    let mut b = [0u8; 64];
    let mut n = 0;
    let s = if src.is_null() {
        None
    } else {
        // SAFETY: the caller's string ends with a NUL.
        unsafe {
            while *src.add(n) != 0 {
                if n == b.len() {
                    // Longer than any address.
                    return pton(family, Some(b"x"), dst);
                }
                let c = *src.add(n);
                b[n] = if c < 0x80 { c as u8 } else { b'?' };
                n += 1;
            }
        }
        Some(&b[..n])
    };
    // SAFETY: the caller's buffer.
    unsafe { pton(family, s, dst) }
}

/// # Safety
/// `src` is readable for the family's address; `dst` is NULL or writable
/// for `size` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn inet_ntop(family: i32, src: *const u8, dst: *mut u8, size: usize) -> *const u8 {
    // SAFETY: the caller's address.
    let Some(t) = (unsafe { ntop(family, src) }) else { return core::ptr::null() };
    if dst.is_null() || size < t.n + 1 {
        set_error(wsa::WSAEINVAL);
        return core::ptr::null();
    }
    // SAFETY: the caller's buffer holds `size` bytes.
    unsafe {
        core::ptr::copy_nonoverlapping(t.b.as_ptr(), dst, t.n);
        *dst.add(t.n) = 0;
    }
    dst
}

/// # Safety
/// As for [`inet_ntop`], with a UTF-16 buffer of `size` characters.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn InetNtopW(family: i32, src: *const u8, dst: *mut u16, size: usize) -> *const u16 {
    // SAFETY: the caller's address.
    let Some(t) = (unsafe { ntop(family, src) }) else { return core::ptr::null() };
    if dst.is_null() || size < t.n + 1 {
        set_error(wsa::WSAEINVAL);
        return core::ptr::null();
    }
    // SAFETY: the caller's buffer holds `size` characters.
    unsafe {
        for k in 0..t.n {
            *dst.add(k) = u16::from(t.b[k]);
        }
        *dst.add(t.n) = 0;
    }
    dst
}
