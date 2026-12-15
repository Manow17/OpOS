//! Decompression shared by OpOS's image decoders (`opos-image`: PNG's
//! zlib streams) and its package installer (`opos-pkg`: ZIP's deflated
//! entries), and the CRC-32 both check their data with:
//!
//! * [`inflate`]: DEFLATE (RFC 1951) and the zlib wrapper (RFC 1950),
//!   into a buffer whose size the caller gives, so no input can make it
//!   use more memory than that;
//! * [`crc`]: CRC-32 (ISO 3309, the reflected polynomial 0xEDB88320).
//!
//! Written from the RFCs; no other decoder's code was used. Every input
//! is treated as untrusted: a truncated or damaged stream gives an
//! [`Error`], never a panic or a read out of bounds.

#![no_std]

#[cfg(test)]
extern crate std;

pub mod crc;
pub mod inflate;

/// Why a stream could not be decompressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// The input ends before the stream does.
    Truncated,
    /// The stream breaks its format's rules (or would write past the end
    /// of the buffer: "too much data"); the text says which.
    Corrupt(&'static str),
}

impl core::fmt::Display for Error {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Error::Truncated => f.write_str("the data is cut short"),
            Error::Corrupt(why) => write!(f, "damaged data: {why}"),
        }
    }
}

#[cfg(test)]
mod tests;
