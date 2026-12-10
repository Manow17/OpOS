//! PE32+ image parsing for the kernel (building image templates) and
//! ntdll's loader (linking DLLs).
//!
//! Everything is bounds-checked: images come from disk and may be damaged
//! or hostile, so a malformed field is an error, never a panic or an
//! out-of-range access. Laid-out images are read and written through
//! [`ImageMem`], which the kernel implements over template frames and ntdll
//! over mapped memory.

use alloc::vec;
use alloc::vec::Vec;

pub mod res;

/// Why an image was rejected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PeError {
    /// Not an x64 PE32+ image, or a header field is out of range.
    BadFormat(&'static str),
    /// A table points outside the image.
    OutOfBounds,
}

pub type Result<T> = core::result::Result<T, PeError>;

pub const DIR_EXPORT: usize = 0;
pub const DIR_IMPORT: usize = 1;
pub const DIR_RESOURCE: usize = 2;
pub const DIR_EXCEPTION: usize = 3;
pub const DIR_BASERELOC: usize = 5;
pub const DIR_TLS: usize = 9;
pub const DIR_LOAD_CONFIG: usize = 10;
pub const DIR_IAT: usize = 12;
pub const DIR_DELAY_IMPORT: usize = 13;

pub const FILE_EXECUTABLE: u16 = 0x0002;
pub const FILE_DLL: u16 = 0x2000;
pub const SCN_EXECUTE: u32 = 0x2000_0000;
pub const SCN_READ: u32 = 0x4000_0000;
pub const SCN_WRITE: u32 = 0x8000_0000;
pub const SUBSYSTEM_GUI: u16 = 2;
pub const SUBSYSTEM_CONSOLE: u16 = 3;

fn u16_at(d: &[u8], o: usize) -> Result<u16> {
    Ok(u16::from_le_bytes(d.get(o..o.checked_add(2).ok_or(PeError::OutOfBounds)?).ok_or(PeError::OutOfBounds)?.try_into().unwrap()))
}

fn u32_at(d: &[u8], o: usize) -> Result<u32> {
    Ok(u32::from_le_bytes(d.get(o..o.checked_add(4).ok_or(PeError::OutOfBounds)?).ok_or(PeError::OutOfBounds)?.try_into().unwrap()))
}

fn u64_at(d: &[u8], o: usize) -> Result<u64> {
    Ok(u64::from_le_bytes(d.get(o..o.checked_add(8).ok_or(PeError::OutOfBounds)?).ok_or(PeError::OutOfBounds)?.try_into().unwrap()))
}

/// The header fields of an x64 PE32+ image.
#[derive(Clone, Copy, Debug, Default)]
pub struct Headers {
    pub characteristics: u16,
    pub entry_rva: u32,
    pub image_base: u64,
    pub section_alignment: u32,
    pub file_alignment: u32,
    pub size_of_image: u32,
    pub size_of_headers: u32,
    pub subsystem: u16,
    pub dll_characteristics: u16,
    pub stack_reserve: u64,
    pub stack_commit: u64,
    pub heap_reserve: u64,
    pub heap_commit: u64,
    pub major_subsystem_version: u16,
    pub minor_subsystem_version: u16,
    pub major_os_version: u16,
    pub minor_os_version: u16,
    pub size_of_code: u32,
    pub loader_flags: u32,
    pub timestamp: u32,
    pub checksum: u32,
    /// (RVA, size) of each data directory present (others are zero).
    pub dirs: [(u32, u32); 16],
    /// Offset of the section table and its entry count.
    pub section_table: usize,
    pub sections: usize,
}

impl Headers {
    pub fn is_dll(&self) -> bool {
        self.characteristics & FILE_DLL != 0
    }

    pub fn dir(&self, i: usize) -> (u32, u32) {
        self.dirs[i]
    }
}

/// Parses the headers in `d` (the start of the file, at least the headers).
pub fn parse_headers(d: &[u8]) -> Result<Headers> {
    if d.len() < 64 || &d[..2] != b"MZ" {
        return Err(PeError::BadFormat("not an MZ/PE file"));
    }
    let pe = u32_at(d, 0x3C)? as usize;
    if d.get(pe..pe.checked_add(4).ok_or(PeError::OutOfBounds)?) != Some(b"PE\0\0".as_slice()) {
        return Err(PeError::BadFormat("no PE signature"));
    }
    let coff = pe + 4;
    if u16_at(d, coff)? != 0x8664 {
        return Err(PeError::BadFormat("not an x86-64 image"));
    }
    let sections = usize::from(u16_at(d, coff + 2)?);
    let timestamp = u32_at(d, coff + 4)?;
    let opt_size = usize::from(u16_at(d, coff + 16)?);
    let characteristics = u16_at(d, coff + 18)?;
    let opt = coff + 20;
    if u16_at(d, opt)? != 0x20B {
        return Err(PeError::BadFormat("not PE32+"));
    }
    let n_dirs = (u32_at(d, opt + 108)? as usize).min(16);
    if opt_size < 112 + 8 * n_dirs {
        return Err(PeError::BadFormat("optional header too small"));
    }
    let mut dirs = [(0, 0); 16];
    for (i, dir) in dirs.iter_mut().enumerate().take(n_dirs) {
        *dir = (u32_at(d, opt + 112 + 8 * i)?, u32_at(d, opt + 116 + 8 * i)?);
    }
    let h = Headers {
        characteristics,
        entry_rva: u32_at(d, opt + 16)?,
        image_base: u64_at(d, opt + 24)?,
        section_alignment: u32_at(d, opt + 32)?,
        file_alignment: u32_at(d, opt + 36)?,
        major_os_version: u16_at(d, opt + 40)?,
        minor_os_version: u16_at(d, opt + 42)?,
        size_of_code: u32_at(d, opt + 4)?,
        loader_flags: u32_at(d, opt + 104)?,
        major_subsystem_version: u16_at(d, opt + 48)?,
        minor_subsystem_version: u16_at(d, opt + 50)?,
        size_of_image: u32_at(d, opt + 56)?,
        size_of_headers: u32_at(d, opt + 60)?,
        checksum: u32_at(d, opt + 64)?,
        subsystem: u16_at(d, opt + 68)?,
        dll_characteristics: u16_at(d, opt + 70)?,
        stack_reserve: u64_at(d, opt + 72)?,
        stack_commit: u64_at(d, opt + 80)?,
        heap_reserve: u64_at(d, opt + 88)?,
        heap_commit: u64_at(d, opt + 96)?,
        timestamp,
        dirs,
        section_table: opt + opt_size,
        sections,
    };
    if characteristics & FILE_EXECUTABLE == 0 {
        return Err(PeError::BadFormat("not marked executable"));
    }
    if h.size_of_image == 0 {
        return Err(PeError::BadFormat("empty image"));
    }
    Ok(h)
}

/// The headers of any PE image, 32 or 64 bits, for any machine, as far as
/// reading its data goes (data directories, sizes, the section table; the
/// other fields are zero). For files loaded as data, whose resources
/// programs read whatever the files were built for.
pub fn parse_data_headers(d: &[u8]) -> Result<Headers> {
    if d.len() < 64 || &d[..2] != b"MZ" {
        return Err(PeError::BadFormat("not an MZ/PE file"));
    }
    let pe = u32_at(d, 0x3C)? as usize;
    if d.get(pe..pe.checked_add(4).ok_or(PeError::OutOfBounds)?) != Some(b"PE\0\0".as_slice()) {
        return Err(PeError::BadFormat("no PE signature"));
    }
    let coff = pe + 4;
    let sections = usize::from(u16_at(d, coff + 2)?);
    let opt_size = usize::from(u16_at(d, coff + 16)?);
    let opt = coff + 20;
    // (where the data directories start, where their count is)
    let (dirs_at, count_at, image_base) = match u16_at(d, opt)? {
        0x20B => (112, 108, u64_at(d, opt + 24)?),
        0x10B => (96, 92, u64::from(u32_at(d, opt + 28)?)),
        _ => return Err(PeError::BadFormat("unknown optional header")),
    };
    let n_dirs = (u32_at(d, opt + count_at)? as usize).min(16);
    if opt_size < dirs_at + 8 * n_dirs {
        return Err(PeError::BadFormat("optional header too small"));
    }
    let mut dirs = [(0, 0); 16];
    for (i, dir) in dirs.iter_mut().enumerate().take(n_dirs) {
        *dir = (u32_at(d, opt + dirs_at + 8 * i)?, u32_at(d, opt + dirs_at + 4 + 8 * i)?);
    }
    Ok(Headers {
        characteristics: u16_at(d, coff + 18)?,
        timestamp: u32_at(d, coff + 4)?,
        entry_rva: u32_at(d, opt + 16)?,
        image_base,
        section_alignment: u32_at(d, opt + 32)?,
        file_alignment: u32_at(d, opt + 36)?,
        size_of_image: u32_at(d, opt + 56)?,
        size_of_headers: u32_at(d, opt + 60)?,
        dirs,
        section_table: opt + opt_size,
        sections,
        ..Headers::default()
    })
}

/// A section table entry.
#[derive(Clone, Copy, Debug, Default)]
pub struct Section {
    pub name: [u8; 8],
    pub virtual_size: u32,
    pub rva: u32,
    pub raw_size: u32,
    pub raw_offset: u32,
    pub characteristics: u32,
}

impl Section {
    /// Bytes the section spans in memory.
    pub fn span(&self) -> u32 {
        if self.virtual_size == 0 { self.raw_size } else { self.virtual_size }
    }
}

/// Section `i` of the image whose headers are `d`.
pub fn section(d: &[u8], h: &Headers, i: usize) -> Result<Section> {
    let s = h.section_table + i * 40;
    let mut name = [0u8; 8];
    name.copy_from_slice(d.get(s..s + 8).ok_or(PeError::OutOfBounds)?);
    Ok(Section {
        name,
        virtual_size: u32_at(d, s + 8)?,
        rva: u32_at(d, s + 12)?,
        raw_size: u32_at(d, s + 16)?,
        raw_offset: u32_at(d, s + 20)?,
        characteristics: u32_at(d, s + 36)?,
    })
}

/// Where `len` bytes at `rva` lie in the file of an image read as plain
/// data (as LoadLibraryEx's LOAD_LIBRARY_AS_DATAFILE gives it): in the
/// headers, or in one section's raw data. `d` holds the headers (with the
/// section table). None if the bytes are not all in one of those; whether
/// the file is that long is the caller's to check.
pub fn rva_to_offset(d: &[u8], h: &Headers, rva: u32, len: u32) -> Option<u32> {
    let end = rva.checked_add(len)?;
    if end <= h.size_of_headers {
        return Some(rva);
    }
    for i in 0..h.sections {
        let s = section(d, h, i).ok()?;
        if rva >= s.rva && rva - s.rva < s.span() {
            let at = rva - s.rva;
            // The part of the section that has file data.
            if at.checked_add(len)? > s.raw_size {
                return None;
            }
            return s.raw_offset.checked_add(at).filter(|o| o.checked_add(len).is_some());
        }
    }
    None
}

/// Where the byte at `rva` lies in the file of an image read as plain
/// data, as Windows finds the start of a data directory there (only the
/// start is converted; what follows is read from the file as it comes): in
/// the headers, or in the first section whose raw data holds it (from its
/// virtual address, its raw data's size on). Whether the file is that long
/// is the caller's to check.
pub fn rva_to_file_offset(d: &[u8], h: &Headers, rva: u32) -> Option<u32> {
    if rva < h.size_of_headers {
        return Some(rva);
    }
    for i in 0..h.sections {
        let s = section(d, h, i).ok()?;
        if rva >= s.rva && rva - s.rva < s.raw_size {
            return s.raw_offset.checked_add(rva - s.rva);
        }
    }
    None
}

/// A laid-out image (headers and sections at their RVAs).
pub trait ImageMem {
    /// Size of the image in memory.
    fn size(&self) -> u32;
    /// Copies `buf.len()` bytes at `rva`.
    fn read(&self, rva: u32, buf: &mut [u8]) -> Result<()>;
    /// Writes `buf` at `rva`.
    fn write(&mut self, rva: u32, buf: &[u8]) -> Result<()>;

    fn read_u16(&self, rva: u32) -> Result<u16> {
        let mut b = [0; 2];
        self.read(rva, &mut b)?;
        Ok(u16::from_le_bytes(b))
    }
    fn read_u32(&self, rva: u32) -> Result<u32> {
        let mut b = [0; 4];
        self.read(rva, &mut b)?;
        Ok(u32::from_le_bytes(b))
    }
    fn read_u64(&self, rva: u32) -> Result<u64> {
        let mut b = [0; 8];
        self.read(rva, &mut b)?;
        Ok(u64::from_le_bytes(b))
    }
}

/// An image laid out in one byte slice.
pub struct SliceImage<'a>(pub &'a mut [u8]);

impl ImageMem for SliceImage<'_> {
    fn size(&self) -> u32 {
        self.0.len() as u32
    }
    fn read(&self, rva: u32, buf: &mut [u8]) -> Result<()> {
        let s = rva as usize;
        buf.copy_from_slice(self.0.get(s..s.checked_add(buf.len()).ok_or(PeError::OutOfBounds)?).ok_or(PeError::OutOfBounds)?);
        Ok(())
    }
    fn write(&mut self, rva: u32, buf: &[u8]) -> Result<()> {
        let s = rva as usize;
        self.0.get_mut(s..s.checked_add(buf.len()).ok_or(PeError::OutOfBounds)?).ok_or(PeError::OutOfBounds)?.copy_from_slice(buf);
        Ok(())
    }
}

/// Applies the base relocations in directory `(rva, size)` for an image
/// moved by `delta` bytes from its preferred base. Returns how many
/// locations were changed.
pub fn relocate(m: &mut dyn ImageMem, dir: (u32, u32), delta: u64) -> Result<usize> {
    let (mut at, size) = dir;
    let end = at.checked_add(size).ok_or(PeError::OutOfBounds)?;
    if end > m.size() {
        return Err(PeError::OutOfBounds);
    }
    let mut changed = 0;
    while at.checked_add(8).is_some_and(|e| e <= end) {
        let page = m.read_u32(at)?;
        let block = m.read_u32(at + 4)?;
        if block < 8 || block % 2 != 0 || at.checked_add(block).is_none_or(|e| e > end) {
            return Err(PeError::BadFormat("bad relocation block"));
        }
        for k in 0..(block - 8) / 2 {
            let e = m.read_u16(at + 8 + 2 * k)?;
            let target = page.checked_add(u32::from(e & 0xFFF)).ok_or(PeError::OutOfBounds)?;
            match e >> 12 {
                0 => {}
                10 => {
                    let v = m.read_u64(target)?;
                    m.write(target, &v.wrapping_add(delta).to_le_bytes())?;
                    changed += 1;
                }
                3 => {
                    let v = m.read_u32(target)?;
                    m.write(target, &v.wrapping_add(delta as u32).to_le_bytes())?;
                    changed += 1;
                }
                _ => return Err(PeError::BadFormat("unsupported relocation type")),
            }
        }
        at += block;
    }
    Ok(changed)
}

/// Where an export leads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Export {
    /// Code or data at this RVA of the image.
    Rva(u32),
    /// A forwarder string ("DLL.Name" or "DLL.#ordinal") at this RVA,
    /// `len` bytes long (without the NUL).
    Forward { rva: u32, len: u32 },
}

/// The export directory's tables.
#[derive(Clone, Copy, Debug)]
pub struct Exports {
    pub dir: (u32, u32),
    pub ordinal_base: u32,
    pub functions: u32,
    pub names: u32,
    pub function_table: u32,
    pub name_table: u32,
    pub ordinal_table: u32,
}


pub fn exports(m: &dyn ImageMem, dir: (u32, u32)) -> Result<Option<Exports>> {
    if dir.0 == 0 || dir.1 == 0 {
        return Ok(None);
    }
    Ok(Some(Exports {
        dir,
        ordinal_base: m.read_u32(dir.0 + 16)?,
        functions: m.read_u32(dir.0 + 20)?,
        names: m.read_u32(dir.0 + 24)?,
        function_table: m.read_u32(dir.0 + 28)?,
        name_table: m.read_u32(dir.0 + 32)?,
        ordinal_table: m.read_u32(dir.0 + 36)?,
    }))
}

/// The length of the NUL-terminated name at `rva` (no limit but the
/// image's end, as on Windows).
pub fn name_len(m: &dyn ImageMem, rva: u32) -> Result<usize> {
    let mut chunk = [0u8; 64];
    let mut at = rva;
    loop {
        let left = m.size().checked_sub(at).filter(|&l| l > 0).ok_or(PeError::OutOfBounds)?;
        let n = (left as usize).min(chunk.len());
        m.read(at, &mut chunk[..n])?;
        if let Some(z) = chunk[..n].iter().position(|&b| b == 0) {
            return Ok((at - rva) as usize + z);
        }
        at += n as u32;
    }
}

/// The NUL-terminated name at `rva`.
pub fn read_name(m: &dyn ImageMem, rva: u32) -> Result<Vec<u8>> {
    let mut v = vec![0u8; name_len(m, rva)?];
    m.read(rva, &mut v)?;
    Ok(v)
}

/// Compares the NUL-terminated name at `rva` with `name`, as `strcmp`.
pub fn compare_name(m: &dyn ImageMem, rva: u32, name: &[u8]) -> Result<core::cmp::Ordering> {
    let mut chunk = [0u8; 64];
    let mut done = 0usize;
    loop {
        let at = rva.checked_add(done as u32).ok_or(PeError::OutOfBounds)?;
        let left = m.size().checked_sub(at).filter(|&l| l > 0).ok_or(PeError::OutOfBounds)?;
        let n = (left as usize).min(chunk.len());
        m.read(at, &mut chunk[..n])?;
        for &b in &chunk[..n] {
            match name.get(done) {
                _ if b == 0 => return Ok(if done == name.len() { core::cmp::Ordering::Equal } else { core::cmp::Ordering::Less }),
                None => return Ok(core::cmp::Ordering::Greater),
                Some(&c) if b != c => return Ok(b.cmp(&c)),
                Some(_) => done += 1,
            }
        }
    }
}

impl Exports {
    /// The export with ordinal `ordinal` (biased, as imports give it).
    pub fn by_ordinal(&self, m: &dyn ImageMem, ordinal: u32) -> Result<Option<Export>> {
        let Some(index) = ordinal.checked_sub(self.ordinal_base).filter(|&i| i < self.functions) else { return Ok(None) };
        self.entry(m, index)
    }

    fn entry(&self, m: &dyn ImageMem, index: u32) -> Result<Option<Export>> {
        let rva = m.read_u32(self.function_table.checked_add(4 * index).ok_or(PeError::OutOfBounds)?)?;
        if rva == 0 {
            return Ok(None);
        }
        if rva >= self.dir.0 && rva < self.dir.0.saturating_add(self.dir.1) {
            let len = name_len(m, rva)? as u32;
            return Ok(Some(Export::Forward { rva, len }));
        }
        if rva >= m.size() {
            return Err(PeError::OutOfBounds);
        }
        Ok(Some(Export::Rva(rva)))
    }

    /// The export named `name`. `hint` (an index into the name table, from
    /// the import) is tried first; then a binary search (the name table is
    /// sorted).
    pub fn by_name(&self, m: &dyn ImageMem, name: &[u8], hint: u32) -> Result<Option<Export>> {
        let compare = |i: u32| -> Result<core::cmp::Ordering> {
            let rva = m.read_u32(self.name_table.checked_add(4 * i).ok_or(PeError::OutOfBounds)?)?;
            compare_name(m, rva, name)
        };
        let index_of = |i: u32| -> Result<u32> { Ok(u32::from(m.read_u16(self.ordinal_table.checked_add(2 * i).ok_or(PeError::OutOfBounds)?)?)) };
        if hint < self.names {
            if compare(hint)? == core::cmp::Ordering::Equal {
                return self.entry(m, index_of(hint)?);
            }
        }
        let (mut lo, mut hi) = (0u32, self.names);
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            match compare(mid)? {
                core::cmp::Ordering::Equal => return self.entry(m, index_of(mid)?),
                core::cmp::Ordering::Less => lo = mid + 1,
                core::cmp::Ordering::Greater => hi = mid,
            }
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::vec::Vec;

    /// Lays out a host DLL file the way a loader would.
    fn layout(file: &[u8]) -> (Headers, Vec<u8>) {
        let h = parse_headers(file).unwrap();
        let mut img = vec![0u8; h.size_of_image as usize];
        img[..h.size_of_headers as usize].copy_from_slice(&file[..h.size_of_headers as usize]);
        for i in 0..h.sections {
            let s = section(file, &h, i).unwrap();
            let n = s.raw_size.min(s.span()) as usize;
            img[s.rva as usize..s.rva as usize + n].copy_from_slice(&file[s.raw_offset as usize..s.raw_offset as usize + n]);
        }
        (h, img)
    }

    fn system_dll(name: &str) -> Vec<u8> {
        std::fs::read(format!("C:\\Windows\\System32\\{name}")).unwrap()
    }

    #[test]
    fn exports_of_windows_dlls_resolve_like_getprocaddress() {
        for dll in ["kernel32.dll", "ntdll.dll", "msvcrt.dll", "ucrtbase.dll"] {
            let (h, mut img) = layout(&system_dll(dll));
            let m = SliceImage(&mut img);
            let e = exports(&m, h.dir(DIR_EXPORT)).unwrap().unwrap();
            let module = crate::host::module(dll);
            let mut checked = 0;
            for i in 0..e.names {
                let rva = m.read_u32(e.name_table + 4 * i).unwrap();
                let name = &read_name(&m, rva).unwrap()[..];
                let found = e.by_name(&m, name, i).unwrap().unwrap();
                assert_eq!(e.by_name(&m, name, u32::MAX).unwrap(), Some(found), "{dll}: binary search for {}", String::from_utf8_lossy(name));
                if let Export::Rva(r) = found {
                    let real = crate::host::proc(dll, std::str::from_utf8(name).unwrap()) as usize;
                    assert_eq!(real, module + r as usize, "{dll}!{}", String::from_utf8_lossy(name));
                    checked += 1;
                }
            }
            assert!(checked > 500, "{dll}: only {checked} exports checked");
            assert_eq!(e.by_name(&m, b"NoSuchExport", 0).unwrap(), None);
        }
    }

    #[test]
    fn kernel32_has_forwarders() {
        let (h, mut img) = layout(&system_dll("kernel32.dll"));
        let m = SliceImage(&mut img);
        let e = exports(&m, h.dir(DIR_EXPORT)).unwrap().unwrap();
        // HeapAlloc forwards to ntdll.RtlAllocateHeap on Windows 10 and 11.
        let Some(Export::Forward { rva, len }) = e.by_name(&m, b"HeapAlloc", 0).unwrap() else { panic!("HeapAlloc is not forwarded") };
        let name = read_name(&m, rva).unwrap();
        assert_eq!(name.len(), len as usize);
        assert_eq!(name, b"NTDLL.RtlAllocateHeap");
    }

    #[test]
    fn relocations_move_an_image() {
        let (h, mut img) = layout(&system_dll("msvcrt.dll"));
        let orig = img.clone();
        let delta = 0x1234_0000u64;
        let n = relocate(&mut SliceImage(&mut img), h.dir(DIR_BASERELOC), delta).unwrap();
        assert!(n > 100);
        let changed = img.iter().zip(&orig).filter(|(a, b)| a != b).count();
        assert!(changed > 0);
        relocate(&mut SliceImage(&mut img), h.dir(DIR_BASERELOC), delta.wrapping_neg()).unwrap();
        assert_eq!(img, orig, "relocating back restores the image");
    }

    #[test]
    fn damaged_headers_are_errors_not_panics() {
        let file = system_dll("msvcrt.dll");
        let mut x = 0x9E37_79B9_7F4A_7C15u64;
        for _ in 0..20000 {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            let mut d = file[..4096.min(file.len())].to_vec();
            let i = (x % d.len() as u64) as usize;
            d[i] = (x >> 32) as u8;
            if let Ok(h) = parse_headers(&d) {
                for s in 0..h.sections.min(64) {
                    let _ = section(&d, &h, s);
                }
            }
            let _ = parse_headers(&d[..(x as usize >> 40) % d.len()]);
            let _ = parse_data_headers(&d);
            let _ = parse_data_headers(&d[..(x as usize >> 40) % d.len()]);
        }
        let mut img = vec![0u8; 4096];
        assert!(relocate(&mut SliceImage(&mut img), (4000, 200), 1).is_err());
        assert!(relocate(&mut SliceImage(&mut img), (0, 8), 1).is_err());
    }

    /// An image whose export directory names `names` (sorted), each export
    /// at RVA 0x100 * (its index + 1); forwarder strings get their own
    /// entries after them.
    fn export_image(names: &[&[u8]], forwards: &[(&[u8], &[u8])]) -> (Vec<u8>, (u32, u32)) {
        let mut img = vec![0u8; 0x10000];
        let dir = 0x1000u32;
        let total = (names.len() + forwards.len()) as u32;
        let functions = dir + 40;
        let name_table = functions + 4 * total;
        let ordinals = name_table + 4 * total;
        let mut text = ordinals + 2 * total;
        let mut all: Vec<(&[u8], Option<&[u8]>)> = names.iter().map(|&n| (n, None)).collect();
        all.extend(forwards.iter().map(|&(n, f)| (n, Some(f))));
        all.sort_by(|a, b| a.0.cmp(b.0));
        let put32 = |img: &mut Vec<u8>, at: u32, v: u32| img[at as usize..at as usize + 4].copy_from_slice(&v.to_le_bytes());
        let mut strings = Vec::new();
        for (i, (name, fwd)) in all.iter().enumerate() {
            let i = i as u32;
            img[(ordinals + 2 * i) as usize..(ordinals + 2 * i) as usize + 2].copy_from_slice(&(i as u16).to_le_bytes());
            put32(&mut img, name_table + 4 * i, text);
            strings.push((text, name.to_vec()));
            text += name.len() as u32 + 1;
            match fwd {
                Some(f) => {
                    put32(&mut img, functions + 4 * i, text);
                    strings.push((text, f.to_vec()));
                    text += f.len() as u32 + 1;
                }
                None => put32(&mut img, functions + 4 * i, 0x8000 + 0x100 * i),
            }
        }
        for (at, s) in strings {
            img[at as usize..at as usize + s.len()].copy_from_slice(&s);
        }
        put32(&mut img, dir + 16, 1);
        put32(&mut img, dir + 20, total);
        put32(&mut img, dir + 24, total);
        put32(&mut img, dir + 28, functions);
        put32(&mut img, dir + 32, name_table);
        put32(&mut img, dir + 36, ordinals);
        (img, (dir, text - dir))
    }

    #[test]
    fn long_export_names_are_found_and_do_not_hide_others() {
        // Windows has no limit on export names; MSVC accepts identifiers of
        // a few thousand characters.
        let long = vec![b'm'; 3000];
        let longer_fwd = {
            let mut f = b"other.".to_vec();
            f.extend(core::iter::repeat_n(b'x', 2000));
            f
        };
        let names: Vec<&[u8]> = vec![b"alpha", b"beta", &long, b"omega", b"zeta"];
        let (mut img, dir) = export_image(&names, &[(b"q_forwarded", &longer_fwd)]);
        let m = SliceImage(&mut img);
        let e = exports(&m, dir).unwrap().unwrap();
        for (i, n) in [&b"alpha"[..], b"beta", &long, b"omega", b"q_forwarded", b"zeta"].iter().enumerate() {
            for hint in [0, u32::MAX] {
                let found = e.by_name(&m, n, hint).unwrap();
                if *n == b"q_forwarded" {
                    let Some(Export::Forward { rva, len }) = found else { panic!("q_forwarded: {found:?}") };
                    assert_eq!(len as usize, longer_fwd.len());
                    assert_eq!(read_name(&m, rva).unwrap(), longer_fwd);
                } else {
                    assert_eq!(found, Some(Export::Rva(0x8000 + 0x100 * i as u32)), "{}", String::from_utf8_lossy(n));
                }
            }
        }
        assert_eq!(e.by_name(&m, b"nothing", 0).unwrap(), None);
        assert_eq!(e.by_name(&m, &long[..2999], 0).unwrap(), None);
        // A name running off the end of the image is an error, not a hang.
        let size = m.size();
        assert!(read_name(&SliceImage(&mut vec![b'a'; size as usize]), 0).is_err());
    }
}
