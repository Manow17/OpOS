//! OpOS's own image decoders, for the Image Viewer and the File Manager:
//!
//! * [`bmp`]: Windows bitmaps (`BITMAPCOREHEADER`, `BITMAPINFOHEADER` and
//!   its V2-V5 versions; 1, 2, 4, 8, 16, 24 and 32 bits per pixel; BI_RLE4,
//!   BI_RLE8, BI_BITFIELDS and BI_ALPHABITFIELDS; top-down and bottom-up);
//! * [`png`]: PNG (every colour type and bit depth, PLTE and tRNS, the five
//!   filters, Adam7 interlacing), over [`inflate`] (DEFLATE and zlib) and
//!   [`crc`] (the chunks' CRC-32), both from `opos-inflate`, which the
//!   package installer's ZIP reader shares;
//! * [`jpeg`]: baseline sequential JPEG (SOF0, and SOF1 with 8-bit
//!   samples): Huffman coding, any sampling factors that divide the
//!   largest (4:4:4, 4:2:2, 4:2:0, 4:4:0, 4:1:1...), restart markers,
//!   interleaved and non-interleaved scans, greyscale, YCbCr and RGB.
//!
//! Each was written from its public specification (Microsoft's
//! documentation of the bitmap structures, PNG (ISO/IEC 15948 and the W3C
//! recommendation), RFC 1950 and RFC 1951, ITU T.81 and JFIF 1.02); no
//! other decoder's code was used.
//!
//! Every file is treated as untrusted: a truncated or damaged file gives an
//! [`Error`], never a panic, a read out of bounds or an allocation the
//! [`Limits`] do not allow. Large allocations are made with `try_reserve`,
//! so running out of memory is an error too.
//!
//! The result is an [`Image`] of straight (not premultiplied) BGRA pixels,
//! `0xAARRGGBB`, the layout of Windows's 32-bit DIBs; [`Image::into_gfx`]
//! premultiplies it into the [`opos_gfx::Image`] the compositor and the
//! desktop's programs draw with. What the decoders leave out on purpose
//! (colour management among it) is listed in each module.
//!
//! Everything is integer arithmetic, so an image decodes to the same pixels
//! on every machine and in every build.

#![no_std]

extern crate alloc;
#[cfg(test)]
extern crate std;

pub mod bmp;
pub mod inflate;
pub use opos_inflate::crc;
pub mod jpeg;
pub mod png;

use alloc::vec::Vec;

/// Why an image could not be decoded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// Not a BMP, PNG or JPEG file.
    UnknownFormat,
    /// The file ends before the image does.
    Truncated,
    /// The file breaks its format's rules; the text says which.
    Corrupt(&'static str),
    /// A valid file that uses something these decoders leave out (a
    /// progressive or arithmetic-coded JPEG, for example); the text says
    /// what.
    Unsupported(&'static str),
    /// The image is wider, taller or larger than the [`Limits`] allow.
    TooLarge,
    /// The memory for the image could not be had.
    OutOfMemory,
}

impl core::fmt::Display for Error {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Error::UnknownFormat => f.write_str("not a BMP, PNG or JPEG file"),
            Error::Truncated => f.write_str("the file is cut short"),
            Error::Corrupt(why) => write!(f, "damaged file: {why}"),
            Error::Unsupported(what) => write!(f, "not supported: {what}"),
            Error::TooLarge => f.write_str("the image is too large"),
            Error::OutOfMemory => f.write_str("out of memory"),
        }
    }
}

/// The file formats.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Bmp,
    Png,
    Jpeg,
}

/// The largest image a decoder accepts. Checked against the header before
/// anything the size of the image is allocated.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    pub max_width: u32,
    pub max_height: u32,
    /// The largest `width * height`.
    pub max_pixels: u64,
}

impl Limits {
    /// The default cap: 16384 pixels each way and 2^25 (33,554,432) pixels
    /// in all, enough for an 8K photograph (7680 x 4320). The decoded image
    /// then takes at most 128 MiB; while decoding, a PNG needs up to 8
    /// bytes more per pixel (its inflated rows, for 16-bit RGBA) and a JPEG
    /// up to 3 (its component planes).
    pub const DEFAULT: Limits = Limits { max_width: 16384, max_height: 16384, max_pixels: 1 << 25 };

    pub(crate) fn check(&self, width: u64, height: u64) -> Result<(), Error> {
        if width > self.max_width as u64 || height > self.max_height as u64 || width * height > self.max_pixels {
            return Err(Error::TooLarge);
        }
        Ok(())
    }
}

impl Default for Limits {
    fn default() -> Limits {
        Limits::DEFAULT
    }
}

/// A decoded image.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    /// Straight (not premultiplied) BGRA, `0xAARRGGBB` (byte 0 blue ... byte
    /// 3 alpha in memory), `width` pixels a row, rows top-down.
    pub pixels: Vec<u32>,
    /// Some pixel is not fully opaque.
    pub alpha: bool,
}

impl Image {
    /// The image premultiplied, as `opos-gfx` draws it.
    pub fn into_gfx(self) -> opos_gfx::Image {
        let mut pixels = self.pixels;
        if self.alpha {
            for p in pixels.iter_mut() {
                *p = opos_gfx::pixel::premultiply(*p);
            }
        }
        opos_gfx::Image { width: self.width, height: self.height, pixels, opaque: !self.alpha }
    }

    pub(crate) fn new(width: u32, height: u32, fill: u32) -> Result<Image, Error> {
        let pixels = alloc_filled(width as usize * height as usize, fill)?;
        Ok(Image { width, height, pixels, alpha: false })
    }

    /// Sets `alpha` from the pixels.
    pub(crate) fn find_alpha(&mut self) {
        self.alpha = self.pixels.iter().any(|&p| p >> 24 != 0xFF);
    }
}

/// A file's format and size, read from its header alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Info {
    pub format: Format,
    pub width: u32,
    pub height: u32,
}

/// The format of `data`, from its first bytes.
pub fn format(data: &[u8]) -> Option<Format> {
    if data.starts_with(b"BM") {
        Some(Format::Bmp)
    } else if data.starts_with(&png::SIGNATURE) {
        Some(Format::Png)
    } else if data.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some(Format::Jpeg)
    } else {
        None
    }
}

/// The format and size of the image in `data`, without decoding it.
pub fn info(data: &[u8]) -> Result<Info, Error> {
    let format = format(data).ok_or(Error::UnknownFormat)?;
    let (width, height) = match format {
        Format::Bmp => bmp::info(data)?,
        Format::Png => png::info(data)?,
        Format::Jpeg => jpeg::info(data)?,
    };
    Ok(Info { format, width, height })
}

/// Decodes the BMP, PNG or JPEG file in `data` within the default limits.
pub fn decode(data: &[u8]) -> Result<Image, Error> {
    decode_with(data, &Limits::DEFAULT)
}

/// Decodes the BMP, PNG or JPEG file in `data` within `limits`.
pub fn decode_with(data: &[u8], limits: &Limits) -> Result<Image, Error> {
    match format(data).ok_or(Error::UnknownFormat)? {
        Format::Bmp => bmp::decode(data, limits),
        Format::Png => png::decode(data, limits),
        Format::Jpeg => jpeg::decode(data, limits),
    }
}

/// A vector of `n` copies of `fill`, or [`Error::OutOfMemory`].
pub(crate) fn alloc_filled<T: Copy>(n: usize, fill: T) -> Result<Vec<T>, Error> {
    let mut v = Vec::new();
    v.try_reserve_exact(n).map_err(|_| Error::OutOfMemory)?;
    v.resize(n, fill);
    Ok(v)
}

/// Little- and big-endian numbers at `at`, or [`Error::Truncated`].
pub(crate) fn le16(d: &[u8], at: usize) -> Result<u16, Error> {
    match d.get(at..at.checked_add(2).ok_or(Error::Truncated)?) {
        Some(b) => Ok(u16::from_le_bytes([b[0], b[1]])),
        None => Err(Error::Truncated),
    }
}

pub(crate) fn le32(d: &[u8], at: usize) -> Result<u32, Error> {
    match d.get(at..at.checked_add(4).ok_or(Error::Truncated)?) {
        Some(b) => Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]])),
        None => Err(Error::Truncated),
    }
}

pub(crate) fn be16(d: &[u8], at: usize) -> Result<u16, Error> {
    match d.get(at..at.checked_add(2).ok_or(Error::Truncated)?) {
        Some(b) => Ok(u16::from_be_bytes([b[0], b[1]])),
        None => Err(Error::Truncated),
    }
}

pub(crate) fn be32(d: &[u8], at: usize) -> Result<u32, Error> {
    match d.get(at..at.checked_add(4).ok_or(Error::Truncated)?) {
        Some(b) => Ok(u32::from_be_bytes([b[0], b[1], b[2], b[3]])),
        None => Err(Error::Truncated),
    }
}

#[cfg(test)]
mod tests;
