//! A reader of DER (ITU-T X.690): what certificates and keys are written
//! in. It takes bytes from anywhere: every length is checked, nothing is
//! copied, nothing panics.
//!
//! An element is its tag byte, its length and its content; constructed ones
//! hold elements. Only one-byte tags exist here (certificates use no other),
//! and lengths are definite and at most 32 bits.

pub const BOOLEAN: u8 = 1;
pub const INTEGER: u8 = 2;
pub const BIT_STRING: u8 = 3;
pub const OCTET_STRING: u8 = 4;
pub const NULL: u8 = 5;
pub const OID: u8 = 6;
pub const UTC_TIME: u8 = 0x17;
pub const GENERALIZED_TIME: u8 = 0x18;
pub const SEQUENCE: u8 = 0x30;
pub const SET: u8 = 0x31;

/// The tag of a context's part `n`, constructed or not.
pub const fn context(n: u8, constructed: bool) -> u8 {
    0x80 | n | if constructed { 0x20 } else { 0 }
}

/// Why something is not DER.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// The bytes end within an element.
    Short,
    /// Another element than asked for, or a length that DER does not have.
    Unexpected,
}

/// One element.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Element<'a> {
    pub tag: u8,
    /// All of it, tag and length included.
    pub raw: &'a [u8],
    pub content: &'a [u8],
}

impl<'a> Element<'a> {
    /// The elements within.
    pub fn inside(&self) -> Reader<'a> {
        Reader::new(self.content)
    }
}

/// Reads elements one after the other.
#[derive(Clone, Copy, Debug)]
pub struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    pub const fn new(bytes: &'a [u8]) -> Self {
        Self(bytes)
    }

    /// What is not read yet.
    pub const fn rest(&self) -> &'a [u8] {
        self.0
    }

    pub const fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The next element, whatever it is.
    pub fn any(&mut self) -> Result<Element<'a>, Error> {
        let all = self.0;
        let (&tag, &first) = (all.first().ok_or(Error::Short)?, all.get(1).ok_or(Error::Short)?);
        let (header, length) = match first {
            0..=0x7F => (2, usize::from(first)),
            0x81..=0x84 => {
                let digits = usize::from(first & 0x7F);
                let bytes = all.get(2..2 + digits).ok_or(Error::Short)?;
                (2 + digits, bytes.iter().fold(0, |n, &b| n << 8 | usize::from(b)))
            }
            _ => return Err(Error::Unexpected),
        };
        let end = header.checked_add(length).ok_or(Error::Unexpected)?;
        let raw = all.get(..end).ok_or(Error::Short)?;
        self.0 = &all[end..];
        Ok(Element { tag, raw, content: &raw[header..] })
    }

    /// The next element if its tag is `tag`.
    pub fn read(&mut self, tag: u8) -> Result<Element<'a>, Error> {
        match self.0.first() {
            Some(&t) if t != tag => Err(Error::Unexpected),
            _ => self.any(),
        }
    }

    /// The next element if it is there and its tag is `tag`.
    pub fn optional(&mut self, tag: u8) -> Result<Option<Element<'a>>, Error> {
        if self.0.first() == Some(&tag) { self.any().map(Some) } else { Ok(None) }
    }

    /// The elements within the next one, which has the tag `tag`.
    pub fn within(&mut self, tag: u8) -> Result<Reader<'a>, Error> {
        self.read(tag).map(|e| e.inside())
    }

    /// Nothing may be left.
    pub fn end(&self) -> Result<(), Error> {
        if self.0.is_empty() { Ok(()) } else { Err(Error::Unexpected) }
    }

    /// The bytes of a number that is not negative, without the leading zero.
    pub fn unsigned(&mut self) -> Result<&'a [u8], Error> {
        match self.read(INTEGER)?.content {
            [] => Err(Error::Unexpected),
            [0, rest @ ..] if !rest.is_empty() => Ok(rest),
            [first, ..] if first & 0x80 != 0 => Err(Error::Unexpected),
            all => Ok(all),
        }
    }

    /// A string of bits: its bytes and how many bits of the last are unused.
    pub fn bits(&mut self) -> Result<(&'a [u8], u8), Error> {
        match self.read(BIT_STRING)?.content {
            [unused @ 0..=7, bytes @ ..] if *unused == 0 || !bytes.is_empty() => Ok((bytes, *unused)),
            _ => Err(Error::Unexpected),
        }
    }
}

#[cfg(test)]
#[path = "tests/der.rs"]
mod tests;
