//! A module's exports: its symbols. A module that lies in the process is
//! read there, any other from its file.

use crate::sys;
use alloc::vec::Vec;
use opos_rtl::pe::{self, Headers, ImageMem, PeError};

/// An export: where it begins, and its name.
pub struct Symbol {
    pub rva: u32,
    pub name: Vec<u8>,
}

/// What a module's headers and exports say.
pub struct Image {
    pub headers: Headers,
    pub symbols: Vec<Symbol>,
}

/// Headers fit in a page.
const HEADERS: usize = 0x1000;
/// No export directory is larger.
const DIRECTORY_LIMIT: u32 = 64 << 20;

/// An image in a process; the export directory, once read, is kept.
struct Mapped {
    process: usize,
    base: u64,
    size: u32,
    start: u32,
    kept: Vec<u8>,
}

impl ImageMem for Mapped {
    fn size(&self) -> u32 {
        self.size
    }
    fn read(&self, rva: u32, to: &mut [u8]) -> pe::Result<()> {
        let at = rva.checked_sub(self.start).map(|at| at as usize);
        if let Some(from) = at.and_then(|at| self.kept.get(at..at + to.len())) {
            to.copy_from_slice(from);
            return Ok(());
        }
        sys::read(self.process, self.base + u64::from(rva), to).ok_or(PeError::OutOfBounds)
    }
    fn write(&mut self, _rva: u32, _from: &[u8]) -> pe::Result<()> {
        Err(PeError::OutOfBounds)
    }
}

/// An image as its file has it.
struct Filed<'a> {
    bytes: &'a [u8],
    headers: Headers,
}

impl ImageMem for Filed<'_> {
    fn size(&self) -> u32 {
        self.headers.size_of_image
    }
    fn read(&self, rva: u32, to: &mut [u8]) -> pe::Result<()> {
        // Bytes behind the section's file data are zero, as when mapped.
        to.fill(0);
        for (i, to) in to.iter_mut().enumerate() {
            let rva = rva.checked_add(i as u32).filter(|&rva| rva < self.size()).ok_or(PeError::OutOfBounds)?;
            if let Some(at) = pe::rva_to_file_offset(self.bytes, &self.headers, rva) {
                *to = *self.bytes.get(at as usize).ok_or(PeError::OutOfBounds)?;
            }
        }
        Ok(())
    }
    fn write(&mut self, _rva: u32, _from: &[u8]) -> pe::Result<()> {
        Err(PeError::OutOfBounds)
    }
}

/// The image at `base` of a process.
pub fn mapped(process: usize, base: u64) -> Option<Image> {
    let mut start = alloc::vec![0_u8; HEADERS];
    sys::read(process, base, &mut start)?;
    let headers = pe::parse_headers(&start).ok()?;
    let mut image = Mapped { process, base, size: headers.size_of_image, start: 0, kept: start };
    let (rva, size) = headers.dir(pe::DIR_EXPORT);
    if size <= DIRECTORY_LIMIT {
        let mut directory = alloc::vec![0_u8; size as usize];
        if image.read(rva, &mut directory).is_ok() {
            (image.start, image.kept) = (rva, directory);
        }
    }
    Some(Image { symbols: symbols(&image, &headers), headers })
}

/// The image of a file.
pub fn filed(bytes: &[u8]) -> Option<Image> {
    let headers = pe::parse_headers(bytes).ok()?;
    let image = Filed { bytes, headers };
    Some(Image { symbols: symbols(&image, &headers), headers })
}

/// The named exports in order of their addresses. What leads to another DLL
/// is no address here; damaged tables end the list.
fn symbols(image: &dyn ImageMem, headers: &Headers) -> Vec<Symbol> {
    let Ok(Some(exports)) = pe::exports(image, headers.dir(pe::DIR_EXPORT)) else { return Vec::new() };
    let named = |i: u32| -> pe::Result<Option<Symbol>> {
        let index = image.read_u16(exports.ordinal_table.saturating_add(2 * i))?;
        let entry = exports.by_ordinal(image, exports.ordinal_base.saturating_add(u32::from(index)))?;
        let Some(pe::Export::Rva(rva)) = entry else { return Ok(None) };
        let name = image.read_u32(exports.name_table.saturating_add(4 * i))?;
        Ok(Some(Symbol { rva, name: pe::read_name(image, name)? }))
    };
    // An ordinal is 16 bits wide: no more names than that.
    let all = (0..exports.names.min(1 << 16)).map_while(|i| named(i).ok());
    let mut symbols: Vec<Symbol> = all.flatten().collect();
    symbols.sort_by_key(|s| s.rva);
    symbols
}
