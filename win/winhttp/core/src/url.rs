//! Addresses in UTF-16: taken apart as WinHttpCrackUrl does it (whurl.c),
//! escaped and unescaped.

use crate::errors::*;
use alloc::string::String;
use alloc::vec::Vec;

/// INTERNET_SCHEME_*.
pub const HTTP: i32 = 1;
pub const HTTPS: i32 = 2;
pub const FTP: i32 = 3;

/// An address's parts, each a piece of the text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Parts<'a> {
    pub kind: i32,
    pub scheme: &'a [u16],
    pub user: Option<&'a [u16]>,
    pub password: Option<&'a [u16]>,
    /// With the brackets of an IPv6 address.
    pub host: &'a [u16],
    /// As written, or the scheme's own (0 for FTP).
    pub port: u16,
    pub path: &'a [u16],
    /// From the `?` or the `#`.
    pub extra: &'a [u16],
}

fn cut(text: &[u16], at: usize) -> (&[u16], &[u16]) {
    (&text[..at], &text[at..])
}

fn find(text: &[u16], any: &[u8]) -> Option<usize> {
    text.iter().position(|&c| u8::try_from(c).is_ok_and(|c| any.contains(&c)))
}

/// Whether `text` is `word`, letters of either case.
pub fn is(text: &[u16], word: &str) -> bool {
    text.len() == word.len() && text.iter().zip(word.bytes()).all(|(&a, b)| u8::try_from(a).is_ok_and(|a| a.eq_ignore_ascii_case(&b)))
}

pub fn split(url: &[u16]) -> Result<Parts<'_>, u32> {
    let (scheme, rest) = cut(url, find(url, b":").ok_or(UNRECOGNIZED_SCHEME)?);
    let (kind, usual) = [("http", HTTP, 80), ("https", HTTPS, 443), ("ftp", FTP, 0)].iter().find(|s| is(scheme, s.0)).map(|s| (s.1, s.2)).ok_or(UNRECOGNIZED_SCHEME)?;
    let rest = rest.strip_prefix(&[b':', b'/', b'/'].map(u16::from)).ok_or(INVALID_URL)?;
    let (authority, rest) = cut(rest, find(rest, b"/?#").unwrap_or(rest.len()));
    let (path, extra) = cut(rest, find(rest, b"?#").unwrap_or(rest.len()));
    let (who, at) = match find(authority, b"@") {
        Some(i) => (Some(&authority[..i]), &authority[i + 1..]),
        None => (None, authority),
    };
    let (user, password) = match who.map(|w| (w, find(w, b":"))) {
        Some((w, Some(i))) => (Some(&w[..i]), Some(&w[i + 1..])),
        Some((w, None)) => (Some(w), None),
        None => (None, None),
    };
    // The colons of an IPv6 address are in its brackets.
    let from = if at.first() == Some(&u16::from(b'[')) { find(at, b"]").ok_or(INVALID_URL)? } else { 0 };
    let (host, port) = cut(at, find(&at[from..], b":").map_or(at.len(), |i| from + i));
    if host.is_empty() || find(host, b"@").is_some() {
        return Err(INVALID_URL);
    }
    let port = match port.get(1..) {
        None | Some([]) => usual,
        Some(digits) => digits.iter().try_fold(0u32, |n, &c| char::from_u32(c.into())?.to_digit(10).map(|d| n * 10 + d).filter(|&n| n <= 65535)).ok_or(INVALID_URL)? as u16,
    };
    Ok(Parts { kind, scheme, user, password, host, port, path, extra })
}

/// Whether `text` can be a server's name or address: it goes into a line of
/// the request.
pub fn is_host(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_graphic() && !b"/\\?#@".contains(&b))
}

/// How much [`escape`] escapes.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Style {
    /// ICU_ESCAPE: everything unusual is escaped, `%` and letters beyond
    /// ASCII too.
    Whole,
    /// A request's target: what is escaped already stays, and letters
    /// beyond ASCII go out in UTF-8.
    Target,
    /// Only spaces and what would end the line.
    Least,
}

/// Escapes `text`.
pub fn escape(text: &[u16], style: Style) -> String {
    let mut out = String::new();
    for c in char::decode_utf16(text.iter().copied()).map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER)) {
        let escaped = match c {
            '%' | '~' => style == Style::Whole,
            c if c <= ' ' || c == '\x7F' => true,
            '"' | '<' | '>' | '{' | '}' | '|' | '\\' | '^' | '[' | ']' | '`' | '#' => style != Style::Least,
            c => !c.is_ascii() && style == Style::Whole,
        };
        if !escaped {
            out.push(c);
            continue;
        }
        for b in c.encode_utf8(&mut [0; 4]).bytes() {
            out.push('%');
            for digit in [b >> 4, b & 15] {
                out.push(char::from(b"0123456789ABCDEF"[usize::from(digit)]));
            }
        }
    }
    out
}

/// Every `%XX` as the character it stands for.
pub fn unescape(text: &[u16]) -> Vec<u16> {
    let digit = |i: usize| text.get(i).and_then(|&c| char::from_u32(c.into())).and_then(|c| c.to_digit(16));
    let mut out = Vec::with_capacity(text.len());
    let mut i = 0;
    while i < text.len() {
        match (text[i] == u16::from(b'%')).then(|| digit(i + 1).zip(digit(i + 2))).flatten() {
            Some((high, low)) => {
                out.push((high * 16 + low) as u16);
                i += 3;
            }
            None => {
                out.push(text[i]);
                i += 1;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    #[test]
    fn parts() {
        let show = |s: &str| {
            let url = wide(s);
            let text = |t: &[u16]| String::from_utf16(t).unwrap();
            split(&url).map(|p| alloc::format!("{} {:?} {:?} {} {} {} {}", p.kind, p.user.map(text), p.password.map(text), text(p.host), p.port, text(p.path), text(p.extra)))
        };
        assert_eq!(show("HTTP://a:b@h:81/p?q#f").unwrap(), r#"1 Some("a") Some("b") h 81 /p ?q#f"#);
        assert_eq!(show("https://[::1]:5").unwrap(), "2 None None [::1] 5  ");
        assert_eq!(show("http://h:?x/y").unwrap(), "1 None None h 80  ?x/y");
        for (bad, error) in [("http://", INVALID_URL), ("http://h:65536", INVALID_URL), ("http://h:99999999999999999999", INVALID_URL), ("http:x", INVALID_URL), ("http://[::1", INVALID_URL), ("http://a@b@h", INVALID_URL), ("ws://h", UNRECOGNIZED_SCHEME), ("h/x", UNRECOGNIZED_SCHEME), ("", UNRECOGNIZED_SCHEME)] {
            assert_eq!(show(bad), Err(error), "{bad}");
        }
    }

    #[test]
    fn hosts() {
        assert!(["h", "a.b-c", "127.0.0.1", "[::1]"].into_iter().all(is_host));
        assert!(!["", "a b", "a\r\nX", "a/b", "a@b", "a\\b", "\u{e9}"].into_iter().any(is_host));
    }

    #[test]
    fn escapes() {
        assert_eq!(escape(&wide("/a b%20\u{e9}~#"), Style::Whole), "/a%20b%2520%C3%A9%7E%23");
        assert_eq!(escape(&wide("/a b%20\u{e9}~#"), Style::Target), "/a%20b%20\u{e9}~%23");
        assert_eq!(escape(&wide("\r\n<"), Style::Least), "%0D%0A<");
        assert_eq!(unescape(&wide("%41%zz%4%")), wide("A%zz%4%"));
    }
}
