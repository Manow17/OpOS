//! Header fields: a list in the order they came, the numbers winhttp.h and
//! wininet.h give to the known ones, and the order WinHTTP sends and shows
//! them in (measured with whsync.c: that of http.h's HTTP_HEADER_ID, then
//! the unknown ones, each group as it came).

use crate::errors::*;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

/// HTTP_ADDREQ_FLAG_* (WINHTTP_ADDREQ_FLAG_* are the same).
pub const ADD_IF_NEW: u32 = 0x1000_0000;
pub const ADD: u32 = 0x2000_0000;
pub const COALESCE_WITH_COMMA: u32 = 0x4000_0000;
pub const COALESCE_WITH_SEMICOLON: u32 = 0x0100_0000;
pub const REPLACE: u32 = 0x8000_0000;

/// Queries that are no field (HTTP_QUERY_*).
pub const VERSION: u32 = 18;
pub const STATUS_CODE: u32 = 19;
pub const STATUS_TEXT: u32 = 20;
pub const RAW: u32 = 21;
pub const RAW_LINES: u32 = 22;
pub const REQUEST_METHOD: u32 = 45;
pub const CUSTOM: u32 = 0xFFFF;

/// The field a query's number stands for.
pub fn known(query: u32) -> Option<&'static str> {
    const NAMES: [&str; 79] = [
        "Mime-Version", "Content-Type", "Content-Transfer-Encoding", "Content-Id", "Content-Description", "Content-Length", "Content-Language", "Allow",
        "Public", "Date", "Expires", "Last-Modified", "Message-Id", "Uri", "Derived-From", "Cost", "Link", "Pragma", "", "", "", "", "", "Connection",
        "Accept", "Accept-Charset", "Accept-Encoding", "Accept-Language", "Authorization", "Content-Encoding", "Forwarded", "From", "If-Modified-Since",
        "Location", "Orig-Uri", "Referer", "Retry-After", "Server", "Title", "User-Agent", "WWW-Authenticate", "Proxy-Authenticate", "Accept-Ranges",
        "Set-Cookie", "Cookie", "", "Refresh", "Content-Disposition", "Age", "Cache-Control", "Content-Base", "Content-Location", "Content-MD5",
        "Content-Range", "ETag", "Host", "If-Match", "If-None-Match", "If-Range", "If-Unmodified-Since", "Max-Forwards", "Proxy-Authorization", "Range",
        "Transfer-Encoding", "Upgrade", "Vary", "Via", "Warning", "Expect", "Proxy-Connection", "Unless-Modified-Since", "", "", "", "", "Proxy-Support",
        "Authentication-Info", "PassportURLs", "PassportConfig",
    ];
    NAMES.get(query as usize).copied().filter(|n| !n.is_empty())
}

/// The place of the known fields of requests and of answers.
const COMMON: [&str; 20] = [
    "Cache-Control", "Connection", "Date", "Keep-Alive", "Pragma", "Trailer", "Transfer-Encoding", "Upgrade", "Via", "Warning", "Allow", "Content-Length",
    "Content-Type", "Content-Encoding", "Content-Language", "Content-Location", "Content-MD5", "Content-Range", "Expires", "Last-Modified",
];
const REQUESTS: [&str; 21] = [
    "Accept", "Accept-Charset", "Accept-Encoding", "Accept-Language", "Authorization", "Cookie", "Expect", "From", "Host", "If-Match", "If-Modified-Since",
    "If-None-Match", "If-Range", "If-Unmodified-Since", "Max-Forwards", "Proxy-Authorization", "Referer", "Range", "TE", "Translate", "User-Agent",
];
const ANSWERS: [&str; 10] = ["Accept-Ranges", "Age", "ETag", "Location", "Proxy-Authenticate", "Retry-After", "Server", "Set-Cookie", "Vary", "WWW-Authenticate"];

fn rank(name: &str, own: &[&str]) -> usize {
    COMMON.iter().chain(own).position(|n| n.eq_ignore_ascii_case(name)).unwrap_or(usize::MAX)
}

/// RFC 9110's token.
fn is_name(name: &str) -> bool {
    !name.is_empty() && name.bytes().all(|c| c.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&c))
}

/// What a program gives as one field's value, up to where it would end the
/// line and without other control characters but tabs. WinINet cuts there as
/// well, WinHTTP sends the end of a line as it is, so that more fields can be
/// hidden behind it; both send the other control characters (measured with
/// whlines.c and wiclose.c), which no field may have (RFC 9110 section 5.5).
pub fn one_line(text: &str) -> String {
    text.split(['\r', '\n', '\0']).next().unwrap_or_default().chars().filter(|&c| c == '\t' || c >= ' ' && c != '\x7F').collect()
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Fields(Vec<(String, String)>);

impl Fields {
    pub const fn new() -> Fields {
        Fields(Vec::new())
    }

    /// Lines `Name: value`, however they end; a line without a name is an
    /// error.
    pub fn parse(text: &str) -> Result<Fields, u32> {
        let mut out = Fields::new();
        for line in text.split(['\r', '\n']).filter(|l| !l.is_empty()) {
            let (name, value) = line.split_once(':').ok_or(INVALID_PARAMETER)?;
            let value = value.trim_matches([' ', '\t']);
            if !is_name(name.trim_end()) || value.contains(|c: char| c != '\t' && c.is_control()) {
                return Err(INVALID_PARAMETER);
            }
            out.push(name.trim_end(), value);
        }
        Ok(out)
    }

    pub fn push(&mut self, name: &str, value: &str) {
        self.0.push((name.to_string(), value.to_string()));
    }

    /// Whichever has the name is gone.
    pub fn remove(&mut self, name: &str) {
        self.0.retain(|(n, _)| !n.eq_ignore_ascii_case(name));
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &str)> {
        self.0.iter().map(|(n, v)| (n.as_str(), v.as_str()))
    }

    /// The value of the `index`th field of the name.
    pub fn nth(&self, name: &str, index: usize) -> Option<&str> {
        self.iter().filter(|(n, _)| n.eq_ignore_ascii_case(name)).nth(index).map(|(_, v)| v)
    }

    pub fn get(&self, name: &str) -> Option<&str> {
        self.nth(name, 0)
    }

    /// What Win/HttpAddRequestHeaders does with `text`: the first line it
    /// cannot take ends it.
    pub fn change(&mut self, text: &str, flags: u32) -> Result<(), u32> {
        for (name, value) in Fields::parse(text)?.0 {
            let at = self.0.iter().position(|(n, _)| n.eq_ignore_ascii_case(&name));
            match at {
                Some(at) if flags & REPLACE != 0 => {
                    if value.is_empty() {
                        self.0.remove(at);
                    } else {
                        self.0[at].1 = value;
                    }
                }
                None if flags & REPLACE != 0 && flags & (ADD | ADD_IF_NEW) == 0 => return Err(HEADER_NOT_FOUND),
                Some(_) if flags & ADD_IF_NEW != 0 => return Err(HEADER_ALREADY_EXISTS),
                Some(at) if flags & (COALESCE_WITH_COMMA | COALESCE_WITH_SEMICOLON) != 0 => {
                    self.0[at].1.push_str(if flags & COALESCE_WITH_COMMA != 0 { ", " } else { "; " });
                    self.0[at].1.push_str(&value);
                }
                _ => self.0.push((name, value)),
            }
        }
        Ok(())
    }

    /// In WinHTTP's order for a request.
    pub fn order_request(&mut self) {
        self.0.sort_by_key(|(n, _)| rank(n, &REQUESTS));
    }

    /// Puts a field behind the known ones of an ordered request.
    pub fn put_after_known(&mut self, name: &str, value: &str) {
        let at = self.0.iter().position(|(n, _)| rank(n, &REQUESTS) == usize::MAX).unwrap_or(self.0.len());
        self.0.insert(at, (name.to_string(), value.to_string()));
    }

    /// In WinHTTP's order for an answer.
    pub fn order_answer(&mut self) {
        self.0.sort_by_key(|(n, _)| rank(n, &ANSWERS));
    }

    /// `first`, the fields and an empty line, each with `end` behind it.
    pub fn lines(&self, first: &str, end: &str) -> String {
        let mut out = String::from(first);
        out.push_str(end);
        for (name, value) in self.iter() {
            for part in [name, ": ", value, end] {
                out.push_str(part);
            }
        }
        out.push_str(end);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes() {
        let mut f = Fields::new();
        f.change("A: 1\r\nB:2\r\n", ADD).unwrap();
        f.change("a: 3", ADD).unwrap();
        assert_eq!(f.change("C: 1", REPLACE), Err(HEADER_NOT_FOUND));
        assert_eq!(f.change("b: 1", ADD_IF_NEW), Err(HEADER_ALREADY_EXISTS));
        f.change("A: 9", REPLACE).unwrap();
        f.change("B: x", ADD | COALESCE_WITH_SEMICOLON).unwrap();
        f.change("D: 1", ADD | REPLACE).unwrap();
        assert_eq!(f.lines("GET / HTTP/1.1", "|"), "GET / HTTP/1.1|A: 9|B: 2; x|a: 3|D: 1||");
        f.change("A:", REPLACE).unwrap();
        assert_eq!((f.nth("A", 0), f.nth("A", 1)), (Some("3"), None));
        for bad in ["nothing", "a b: 1", ": 1", "A: \x01"] {
            assert_eq!(f.change(bad, ADD), Err(INVALID_PARAMETER), "{bad:?}");
        }
    }

    #[test]
    fn lines_end_nowhere_else() {
        for (text, line) in [("a\r\nX: 1", "a"), ("a\nX: 1", "a"), ("a\rX: 1", "a"), ("a\0b", "a"), ("a\x01\tb\x7F ", "a\tb "), ("\r\nX: 1", "")] {
            assert_eq!(one_line(text), line, "{text:?}");
        }
    }

    #[test]
    fn order() {
        let mut f = Fields::parse("X: 1\nUser-Agent: u\nHost: h\nY: 2\nconnection: k").unwrap();
        f.order_request();
        f.put_after_known("Content-Length", "1");
        assert_eq!(f.iter().map(|(n, _)| n).collect::<Vec<_>>(), ["connection", "Host", "User-Agent", "Content-Length", "X", "Y"]);
        assert_eq!((known(1), known(33), known(18), known(55), known(78), known(79)), (Some("Content-Type"), Some("Location"), None, Some("Host"), Some("PassportConfig"), None));
    }
}
