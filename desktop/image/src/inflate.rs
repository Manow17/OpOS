//! DEFLATE and zlib for PNG: `opos-inflate`'s decoder (shared with the
//! package installer's ZIP reader), its errors given as this crate's.

use crate::Error;

impl From<opos_inflate::Error> for Error {
    fn from(e: opos_inflate::Error) -> Error {
        match e {
            opos_inflate::Error::Truncated => Error::Truncated,
            opos_inflate::Error::Corrupt(why) => Error::Corrupt(why),
        }
    }
}

pub use opos_inflate::inflate::adler32;

/// See [`opos_inflate::inflate::inflate`].
pub fn inflate(src: &[u8], dst: &mut [u8]) -> Result<(usize, usize), Error> {
    Ok(opos_inflate::inflate::inflate(src, dst)?)
}

/// See [`opos_inflate::inflate::zlib`].
pub fn zlib(src: &[u8], dst: &mut [u8]) -> Result<usize, Error> {
    Ok(opos_inflate::inflate::zlib(src, dst)?)
}
