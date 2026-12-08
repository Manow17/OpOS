//! Resources: `LdrFindResource_U`, `LdrFindResourceDirectory_U` and
//! `LdrAccessResource`, over [`opos_rtl::pe::res`]. kernel32's
//! FindResource, LoadResource and the enumerations are built on them.
//!
//! A module handle is an image's base, or a data-file handle from
//! LoadLibraryEx: base | 1 for a file read into memory as it is (its RVAs
//! go through its section table), base | 2 for a file mapped as an image.
//! Any value may be passed: the headers and the resource directory must be
//! readable memory, and a handle that is no image has no resources
//! (STATUS_RESOURCE_DATA_NOT_FOUND), as on Windows.
//!
//! Nothing is read outside the allocation the module lives in (whatever
//! memory follows it). A file read as data has its own allocation, its
//! length rounded up to a page, as a view of the file has on Windows: a
//! resource directory that runs past it is read as far as it goes, and a
//! lookup that needs more fails as Windows's does, with an access
//! violation (STATUS_ACCESS_VIOLATION); data that runs past it is
//! STATUS_INVALID_IMAGE_FORMAT.
//!
//! A resource path is an array of type, name and language. Types and names
//! below 0x10000 are numbers, others point to NUL-terminated names,
//! compared exactly (kernel32 upper-cases them first, as resource
//! compilers store them).

use crate::nt::NtQueryVirtualMemory;
use opos_rtl::pe::{self, res};

pub const STATUS_RESOURCE_DATA_NOT_FOUND: i32 = 0xC000_0089u32 as i32;
pub const STATUS_RESOURCE_TYPE_NOT_FOUND: i32 = 0xC000_008Au32 as i32;
pub const STATUS_RESOURCE_NAME_NOT_FOUND: i32 = 0xC000_008Bu32 as i32;
pub const STATUS_RESOURCE_LANG_NOT_FOUND: i32 = 0xC000_0204u32 as i32;
const STATUS_INVALID_IMAGE_FORMAT: i32 = 0xC000_007Bu32 as i32;
const STATUS_INVALID_PARAMETER_3: i32 = 0xC000_00F1u32 as i32;
const STATUS_ACCESS_VIOLATION: i32 = 0xC000_0005u32 as i32;

/// The UI languages a lookup with a neutral language tries before taking
/// the first language there is: OpOS's user interface is US English.
const UI_LANGUAGES: &[u16] = &[0x0409, 0x0009];

const MEM_COMMIT: u32 = 0x1000;
const PAGE_NOACCESS: u32 = 0x01;
const PAGE_GUARD: u32 = 0x100;

/// What NtQueryVirtualMemory says of the pages from `p` on: the allocation
/// they belong to, where their run ends, and whether they are committed
/// and readable.
fn region(p: usize) -> Option<(usize, usize, bool)> {
    // MEMORY_BASIC_INFORMATION.
    let mut mbi = [0u8; 48];
    // SAFETY: a valid buffer; our own process.
    let s = unsafe { NtQueryVirtualMemory(usize::MAX, p, 0, mbi.as_mut_ptr() as usize, mbi.len(), 0) };
    if s < 0 {
        return None;
    }
    let field = |o: usize| u64::from_le_bytes(mbi[o..o + 8].try_into().unwrap()) as usize;
    let (base, allocation, size) = (field(0), field(8), field(24));
    let state = u32::from_le_bytes(mbi[32..36].try_into().unwrap());
    let protect = u32::from_le_bytes(mbi[36..40].try_into().unwrap());
    let readable = state == MEM_COMMIT && protect != 0 && protect & (PAGE_NOACCESS | PAGE_GUARD) == 0;
    let end = base.checked_add(size).filter(|&e| e > p)?;
    Some((allocation, end, readable))
}

/// How many of the `want` bytes from `at` on are committed, readable
/// memory of allocation `allocation`, counted from `at`.
fn readable_len(allocation: usize, at: usize, want: usize) -> usize {
    let end = at.saturating_add(want);
    let mut p = at;
    while p < end {
        match region(p) {
            Some((a, next, true)) if a == allocation => p = next,
            _ => break,
        }
    }
    p.min(end) - at
}

/// `len` bytes at `at`.
///
/// # Safety
/// They are readable memory of a module, which stays mapped while its
/// handle is used.
unsafe fn bytes(at: usize, len: usize) -> &'static [u8] {
    // SAFETY: the caller's contract.
    unsafe { core::slice::from_raw_parts(at as *const u8, len) }
}

/// A module's resource directory, checked.
struct Module {
    base: usize,
    /// A file read as data: RVAs go through the section table.
    raw: bool,
    /// The allocation the module lives in: every read stays inside it.
    allocation: usize,
    headers: pe::Headers,
    /// The headers and the section table.
    first: &'static [u8],
    tree: &'static [u8],
    /// The directory runs past the module's memory (`tree` is the part
    /// that is there).
    cut: bool,
}

impl Module {
    fn open(handle: usize) -> Result<Module, i32> {
        let base = handle & !3;
        let raw = handle & 1 != 0;
        let allocation = match (base != 0).then(|| region(base)).flatten() {
            Some((a, _, true)) => a,
            _ => return Err(STATUS_RESOURCE_DATA_NOT_FOUND),
        };
        // SAFETY: the readable part of the module's first page.
        let mut first = unsafe { bytes(base, readable_len(allocation, base, 0x1000)) };
        let headers = pe::parse_data_headers(first).map_err(|_| STATUS_RESOURCE_DATA_NOT_FOUND)?;
        // The section table may go on past the first page.
        let table_end = headers.section_table.saturating_add(40 * headers.sections);
        if table_end > first.len() {
            // SAFETY: the readable part of the module, from its start.
            first = unsafe { bytes(base, readable_len(allocation, base, table_end)) };
        }
        let (rva, size) = headers.dir(pe::DIR_RESOURCE);
        if rva == 0 || size == 0 {
            return Err(STATUS_RESOURCE_DATA_NOT_FOUND);
        }
        let mut m = Module { base, raw, allocation, headers, first, tree: &[], cut: false };
        // A file read as data: only where the directory starts is looked up
        // in the section table, as on Windows; the rest is read from the
        // file as it comes, as far as the file goes.
        let at = if raw {
            base + pe::rva_to_file_offset(m.first, &m.headers, rva).ok_or(STATUS_RESOURCE_DATA_NOT_FOUND)? as usize
        } else {
            m.start(rva, size).ok_or(STATUS_RESOURCE_DATA_NOT_FOUND)?
        };
        let have = readable_len(allocation, at, size as usize);
        if have < size as usize && !raw {
            return Err(STATUS_RESOURCE_DATA_NOT_FOUND);
        }
        // SAFETY: the readable part of the directory, in the module.
        m.tree = unsafe { bytes(at, have) };
        m.cut = have < size as usize;
        Ok(m)
    }

    /// Where `len` bytes at `rva` start (not checked readable).
    fn start(&self, rva: u32, len: u32) -> Option<usize> {
        if self.raw {
            let off = pe::rva_to_offset(self.first, &self.headers, rva, len)?;
            return Some(self.base + off as usize);
        }
        (u64::from(rva) + u64::from(len) <= u64::from(self.headers.size_of_image)).then_some(self.base + rva as usize)
    }

    /// The address of `len` bytes at `rva`, all of them in the module's
    /// memory.
    fn address(&self, rva: u32, len: u32) -> Option<usize> {
        let at = self.start(rva, len)?;
        (readable_len(self.allocation, at, len as usize) == len as usize).then_some(at)
    }

    fn tree(&self) -> res::Tree<'static> {
        res::Tree::new(self.tree)
    }

    fn tree_at(&self) -> usize {
        self.tree.as_ptr() as usize
    }

    /// The status of a lookup that could not read what it needed: past the
    /// module's memory, an access violation (Windows reads it and faults);
    /// else a directory that points outside itself.
    fn read_error(&self) -> i32 {
        if self.cut { STATUS_ACCESS_VIOLATION } else { STATUS_INVALID_IMAGE_FORMAT }
    }
}

/// A type or name of a resource path.
///
/// # Safety
/// A value of 0x10000 or more points to a NUL-terminated name.
unsafe fn id(v: usize) -> Name {
    if v >> 16 == 0 {
        return Name::Num(v as u16);
    }
    // SAFETY: the caller's contract.
    unsafe { Name::Str(core::slice::from_raw_parts(v as *const u16, crate::crt::wcslen(v as *const u16))) }
}

enum Name {
    Num(u16),
    Str(&'static [u16]),
}

impl Name {
    fn as_id(&self) -> res::Id<'_> {
        match self {
            Name::Num(n) => res::Id::Num(*n),
            Name::Str(s) => res::Id::Name(s),
        }
    }
}

fn miss_status(m: res::Miss) -> i32 {
    match m {
        res::Miss::Type => STATUS_RESOURCE_TYPE_NOT_FOUND,
        res::Miss::Name => STATUS_RESOURCE_NAME_NOT_FOUND,
        res::Miss::Language => STATUS_RESOURCE_LANG_NOT_FOUND,
    }
}

/// LdrFindResource_U(module, path, level, out data entry): the
/// IMAGE_RESOURCE_DATA_ENTRY for a type, name and language (level 3, the
/// only one it takes).
///
/// # Safety
/// `path` has `level` entries (see the module notes); `entry` is writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LdrFindResource_U(module: usize, path: *const usize, level: u32, entry: *mut usize) -> i32 {
    if level != 3 {
        return STATUS_INVALID_PARAMETER_3;
    }
    let m = match Module::open(module) {
        Ok(m) => m,
        Err(s) => return s,
    };
    // SAFETY: the caller's path of three entries.
    let (ty, name, lang) = unsafe { (id(path.read()), id(path.add(1).read()), path.add(2).read() as u16) };
    match m.tree().find_data(ty.as_id(), name.as_id(), lang, UI_LANGUAGES) {
        Ok(Ok(at)) => {
            // SAFETY: the caller's out pointer.
            unsafe { entry.write(m.tree_at() + at as usize) };
            0
        }
        Ok(Err(miss)) => miss_status(miss),
        Err(_) => m.read_error(),
    }
}

/// LdrFindResourceDirectory_U(module, path, level, out directory): the
/// IMAGE_RESOURCE_DIRECTORY `level` steps down the path (0 = the root, 1 =
/// a type's names, 2 = a name's languages). Languages lead to data, not to
/// directories: level 3 finds none.
///
/// # Safety
/// As [`LdrFindResource_U`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LdrFindResourceDirectory_U(module: usize, path: *const usize, level: u32, dir: *mut usize) -> i32 {
    if level > 3 {
        return STATUS_INVALID_PARAMETER_3;
    }
    let m = match Module::open(module) {
        Ok(m) => m,
        Err(s) => return s,
    };
    let steps = level.min(2) as usize;
    let mut names = [Name::Num(0), Name::Num(0)];
    for (i, n) in names.iter_mut().enumerate().take(steps) {
        // SAFETY: the caller's path of `level` entries.
        *n = unsafe { id(path.add(i).read()) };
    }
    let ids = [names[0].as_id(), names[1].as_id()];
    match m.tree().find_table(&ids[..steps]) {
        Ok(Ok(_)) if level == 3 => STATUS_RESOURCE_LANG_NOT_FOUND,
        // (The table is there to be read.)
        Ok(Ok(at)) if m.tree().count(at).is_err() => m.read_error(),
        Ok(Ok(at)) => {
            // SAFETY: the caller's out pointer.
            unsafe { dir.write(m.tree_at() + at as usize) };
            0
        }
        Ok(Err(miss)) => miss_status(miss),
        Err(_) => m.read_error(),
    }
}

/// LdrAccessResource(module, data entry, out address, out size): where a
/// resource's data is. The entry must lie in the module's resource
/// directory, and the data in the module's memory
/// (STATUS_INVALID_IMAGE_FORMAT otherwise, as on Windows).
///
/// # Safety
/// `address` and `size` are NULL or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LdrAccessResource(module: usize, entry: usize, address: *mut usize, size: *mut u32) -> i32 {
    let m = match Module::open(module) {
        Ok(m) => m,
        Err(s) => return s,
    };
    let start = m.tree_at();
    let inside = entry >= start && entry - start <= m.tree.len().saturating_sub(res::DATA_ENTRY_SIZE as usize);
    if !inside || m.tree.len() < res::DATA_ENTRY_SIZE as usize {
        return STATUS_INVALID_IMAGE_FORMAT;
    }
    let Ok(d) = m.tree().data((entry - start) as u32) else { return STATUS_INVALID_IMAGE_FORMAT };
    let Some(at) = m.address(d.rva, d.size) else { return STATUS_INVALID_IMAGE_FORMAT };
    // SAFETY: the caller's out pointers.
    unsafe {
        if !address.is_null() {
            address.write(at);
        }
        if !size.is_null() {
            size.write(d.size);
        }
    }
    0
}

/// OpOS's own, for kernel32's enumerations: the address and size of
/// `module`'s resource directory, checked as the lookups check it, so that
/// the directories LdrFindResourceDirectory_U returns can be walked with
/// bounds; and the status of a read past them (STATUS_ACCESS_VIOLATION
/// when the directory runs past the module's memory).
///
/// # Safety
/// `address`, `size` and `past` are writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpLdrResourceTree(module: usize, address: *mut usize, size: *mut usize, past: *mut i32) -> i32 {
    match Module::open(module) {
        Ok(m) => {
            // SAFETY: the caller's out pointers.
            unsafe {
                address.write(m.tree_at());
                size.write(m.tree.len());
                past.write(m.read_error());
            }
            0
        }
        Err(s) => s,
    }
}