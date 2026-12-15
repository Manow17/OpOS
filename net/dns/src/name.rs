//! Domain names (RFC 1035 3.1 and 4.1.4).
//!
//! A [`Name`] keeps its wire form without compression: length-prefixed
//! labels and the root's zero byte, at most [`MAX_NAME`] bytes, labels of
//! at most [`MAX_LABEL`]. Comparison ignores ASCII case (RFC 4343);
//! the case of the bytes is kept.
//!
//! Reading a name from a message follows compression pointers, each of
//! which must point before the bytes read since the last one: every jump
//! goes strictly backwards past everything read, so a name cannot loop,
//! and is read in at most as many steps as the message has bytes.

use crate::message::Error;
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;

/// Longest name on the wire, its length bytes and the root's included.
pub const MAX_NAME: usize = 255;
/// Longest label.
pub const MAX_LABEL: usize = 63;

#[derive(Clone, Eq)]
pub struct Name {
    wire: Vec<u8>,
}

impl PartialEq for Name {
    fn eq(&self, other: &Name) -> bool {
        self.wire.eq_ignore_ascii_case(&other.wire)
    }
}

impl fmt::Debug for Name {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}", self.to_text())
    }
}

impl fmt::Display for Name {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_text())
    }
}

impl Name {
    /// The root, `.`.
    pub fn root() -> Name {
        Name { wire: alloc::vec![0] }
    }

    /// A name from its text: labels between dots, an optional final dot
    /// (`.` alone is the root). Empty labels, labels longer than 63 bytes
    /// and names longer than 255 bytes on the wire are refused. Any byte
    /// but `.` may be in a label (DNS labels are bytes; host names are a
    /// rule for the names, not for DNS).
    pub fn from_text(s: &str) -> Result<Name, Error> {
        Self::from_bytes(s.as_bytes())
    }

    pub fn from_bytes(s: &[u8]) -> Result<Name, Error> {
        if s == b"." {
            return Ok(Name::root());
        }
        let s = s.strip_suffix(b".").unwrap_or(s);
        if s.is_empty() {
            return Err(Error::EmptyLabel);
        }
        let mut wire = Vec::with_capacity(s.len() + 2);
        for label in s.split(|&c| c == b'.') {
            if label.is_empty() {
                return Err(Error::EmptyLabel);
            }
            if label.len() > MAX_LABEL {
                return Err(Error::LabelTooLong);
            }
            wire.push(label.len() as u8);
            wire.extend_from_slice(label);
        }
        wire.push(0);
        if wire.len() > MAX_NAME {
            return Err(Error::NameTooLong);
        }
        Ok(Name { wire })
    }

    /// Reads the name at `at` in `msg`, following compression pointers.
    /// Returns it and the offset just after it where it was written (after
    /// its first pointer, if it has one).
    pub fn read(msg: &[u8], at: usize) -> Result<(Name, usize), Error> {
        let mut wire = Vec::with_capacity(32);
        let mut pos = at;
        // Pointers must go below this: the lowest offset read so far.
        let mut floor = at;
        let mut end = None;
        loop {
            let len = *msg.get(pos).ok_or(Error::Truncated)?;
            match len & 0xC0 {
                0x00 => {
                    let l = usize::from(len);
                    if l == 0 {
                        wire.push(0);
                        if wire.len() > MAX_NAME {
                            return Err(Error::NameTooLong);
                        }
                        return Ok((Name { wire }, end.unwrap_or(pos + 1)));
                    }
                    let label = msg.get(pos + 1..pos + 1 + l).ok_or(Error::Truncated)?;
                    if wire.len() + 1 + l + 1 > MAX_NAME {
                        return Err(Error::NameTooLong);
                    }
                    wire.push(len);
                    wire.extend_from_slice(label);
                    pos += 1 + l;
                }
                0xC0 => {
                    let low = *msg.get(pos + 1).ok_or(Error::Truncated)?;
                    let target = (usize::from(len & 0x3F) << 8) | usize::from(low);
                    if end.is_none() {
                        end = Some(pos + 2);
                    }
                    if target >= floor {
                        return Err(Error::BadPointer);
                    }
                    floor = target;
                    pos = target;
                }
                // 0x40 (extended label types, RFC 6891 obsoleted them) and
                // 0x80 (reserved).
                _ => return Err(Error::BadLabelType),
            }
        }
    }

    /// The wire form, uncompressed.
    pub fn wire(&self) -> &[u8] {
        &self.wire
    }

    pub fn write(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.wire);
    }

    /// Writes the name, pointing at an earlier copy of its longest suffix
    /// already in `out` (offsets of names written so far are kept in
    /// `table`). For answers built by the tests.
    pub fn write_compressed(&self, out: &mut Vec<u8>, table: &mut Vec<(usize, Name)>) {
        let mut at = 0;
        while self.wire[at] != 0 {
            let suffix = Name { wire: self.wire[at..].to_vec() };
            if let Some((off, _)) = table.iter().find(|(_, n)| *n == suffix) {
                out.extend_from_slice(&(0xC000u16 | *off as u16).to_be_bytes());
                return;
            }
            if out.len() < 0x4000 {
                table.push((out.len(), suffix));
            }
            let l = usize::from(self.wire[at]);
            out.extend_from_slice(&self.wire[at..at + 1 + l]);
            at += 1 + l;
        }
        out.push(0);
    }

    pub fn is_root(&self) -> bool {
        self.wire == [0]
    }

    pub fn labels(&self) -> Labels<'_> {
        Labels { wire: &self.wire, at: 0 }
    }

    pub fn label_count(&self) -> usize {
        self.labels().count()
    }

    /// The name with `suffix`'s labels after its own.
    pub fn join(&self, suffix: &Name) -> Result<Name, Error> {
        let mut wire = self.wire[..self.wire.len() - 1].to_vec();
        wire.extend_from_slice(&suffix.wire);
        if wire.len() > MAX_NAME {
            return Err(Error::NameTooLong);
        }
        Ok(Name { wire })
    }

    /// The text form without the final dot (the root is `.`), as Windows
    /// shows names. Bytes that are not printable ASCII, and dots inside
    /// labels, are written `\ddd` (RFC 4343 2.1).
    pub fn to_text(&self) -> String {
        if self.is_root() {
            return String::from(".");
        }
        let mut s = String::with_capacity(self.wire.len());
        for (k, l) in self.labels().enumerate() {
            if k > 0 {
                s.push('.');
            }
            for &c in l {
                if c.is_ascii_graphic() && c != b'.' && c != b'\\' {
                    s.push(c as char);
                } else {
                    s.push('\\');
                    s.push((b'0' + c / 100) as char);
                    s.push((b'0' + c / 10 % 10) as char);
                    s.push((b'0' + c % 10) as char);
                }
            }
        }
        s
    }

    /// The labels' bytes joined with dots, without escapes (for names
    /// handed back to programs as they were asked for).
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut v = Vec::with_capacity(self.wire.len());
        for (k, l) in self.labels().enumerate() {
            if k > 0 {
                v.push(b'.');
            }
            v.extend_from_slice(l);
        }
        v
    }

    /// The name in lower case (for keys).
    pub fn lower(&self) -> Name {
        Name { wire: self.wire.to_ascii_lowercase() }
    }
}

pub struct Labels<'a> {
    wire: &'a [u8],
    at: usize,
}

impl<'a> Iterator for Labels<'a> {
    type Item = &'a [u8];

    fn next(&mut self) -> Option<&'a [u8]> {
        let l = usize::from(*self.wire.get(self.at)?);
        if l == 0 {
            return None;
        }
        let label = self.wire.get(self.at + 1..self.at + 1 + l)?;
        self.at += 1 + l;
        Some(label)
    }
}
