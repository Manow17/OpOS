//! The loader: maps DLLs, links imports to exports, sets up static TLS and
//! runs DLL initialisation, as Windows's ntdll does.
//!
//! Every loaded image has a [`Module`] whose first part is laid out like
//! Windows's LDR_DATA_TABLE_ENTRY and linked into the three lists of the
//! PEB's PEB_LDR_DATA, so programs that walk those lists find what they
//! expect. All loader state is guarded by the loader lock.
//!
//! Where a DLL comes from:
//! * API set names (`api-ms-win-*`) become the DLL that implements them.
//! * The core system DLLs always come from the system ("known DLLs", an
//!   image section the kernel keeps for each).
//! * Any other DLL is looked for next to the program, then among the system
//!   DLLs, then in the current directory, then along `PATH`.

use crate::heap;
use crate::nt::*;
use crate::sync::Lock;
use crate::teb;
use alloc::boxed::Box;
use alloc::vec::Vec;
use core::cell::UnsafeCell;
use core::ptr;
use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use opos_rtl::pe::{self, Export, ImageMem, PeError};
use opos_winabi::{params as PP, peb as P, teb as T};

pub const STATUS_DLL_NOT_FOUND: i32 = 0xC000_0135u32 as i32;
pub const STATUS_ORDINAL_NOT_FOUND: i32 = 0xC000_0138u32 as i32;
pub const STATUS_ENTRYPOINT_NOT_FOUND: i32 = 0xC000_0139u32 as i32;
pub const STATUS_DLL_INIT_FAILED: i32 = 0xC000_0142u32 as i32;
pub const STATUS_INVALID_IMAGE_FORMAT: i32 = 0xC000_007Bu32 as i32;
pub const STATUS_NO_MEMORY: i32 = 0xC000_0017u32 as i32;
pub const STATUS_INVALID_PARAMETER: i32 = 0xC000_000Du32 as i32;
const CURRENT_PROCESS: usize = usize::MAX;

const DLL_PROCESS_DETACH: u32 = 0;
const DLL_PROCESS_ATTACH: u32 = 1;
const DLL_THREAD_ATTACH: u32 = 2;
const DLL_THREAD_DETACH: u32 = 3;

/// The core system DLLs: always the system's own, never a copy next to
/// the program.
const SYSTEM_ONLY: &[&str] = &["ntdll.dll", "kernel32.dll", "kernelbase.dll", "advapi32.dll", "msvcrt.dll", "ucrtbase.dll", "user32.dll"];
/// Where system DLLs appear to live (for their module paths).
const SYSTEM_DIR: &str = "C:\\Windows\\System32\\";

#[repr(C)]
pub struct ListEntry {
    pub flink: *mut ListEntry,
    pub blink: *mut ListEntry,
}

impl ListEntry {
    const fn empty() -> Self {
        ListEntry { flink: ptr::null_mut(), blink: ptr::null_mut() }
    }

    unsafe fn init_head(h: *mut ListEntry) {
        // SAFETY: the caller's live list head.
        unsafe {
            (*h).flink = h;
            (*h).blink = h;
        }
    }

    unsafe fn push_back(h: *mut ListEntry, e: *mut ListEntry) {
        // SAFETY: a live list head and an unlinked entry.
        unsafe {
            let last = (*h).blink;
            (*e).flink = h;
            (*e).blink = last;
            (*last).flink = e;
            (*h).blink = e;
        }
    }

    unsafe fn unlink(e: *mut ListEntry) {
        // SAFETY: a linked entry.
        unsafe {
            if !(*e).flink.is_null() {
                (*(*e).blink).flink = (*e).flink;
                (*(*e).flink).blink = (*e).blink;
                (*e).flink = ptr::null_mut();
                (*e).blink = ptr::null_mut();
            }
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct UnicodeString {
    pub length: u16,
    pub maximum: u16,
    pub buffer: *mut u16,
}

impl UnicodeString {
    /// The string's characters.
    ///
    /// # Safety
    /// The buffer must hold `length` bytes.
    pub unsafe fn units(&self) -> &[u16] {
        if self.buffer.is_null() {
            return &[];
        }
        // SAFETY: the caller's contract.
        unsafe { core::slice::from_raw_parts(self.buffer, usize::from(self.length / 2)) }
    }
}

/// PEB_LDR_DATA.
#[repr(C)]
pub struct LdrData {
    length: u32,
    initialized: u8,
    ss_handle: usize,
    load_order: ListEntry,
    memory_order: ListEntry,
    init_order: ListEntry,
    entry_in_progress: usize,
    shutdown_in_progress: u8,
    shutdown_thread: usize,
}

/// Static TLS of a module (IMAGE_TLS_DIRECTORY64, already relocated).
#[derive(Clone, Copy)]
pub struct StaticTls {
    start: usize,
    end: usize,
    zero_fill: usize,
    index: usize,
    callbacks: usize,
}

/// A loaded image. The part up to `_windows` matches Windows's
/// LDR_DATA_TABLE_ENTRY on x64.
#[repr(C)]
pub struct Module {
    load_links: ListEntry,
    memory_links: ListEntry,
    init_links: ListEntry,
    pub base: usize,
    pub entry: usize,
    pub size: u32,
    pub full_name: UnicodeString,
    pub base_name: UnicodeString,
    pub flags: u32,
    obsolete_load_count: u16,
    tls_index: u16,
    hash_links: ListEntry,
    timestamp: u32,
    _windows: [u8; 0x120 - 0x84],
    // ------------------------------------------------- OpOS's own ----
    /// References (LoadLibrary, imports, forwarders); u32::MAX = pinned
    /// (the program, ntdll, the system DLLs): never unloaded.
    pub refs: u32,
    pub dll: bool,
    pub initialized: bool,
    /// DllMain was called for DLL_PROCESS_ATTACH (whatever it returned):
    /// it gets DLL_PROCESS_DETACH when the module is unloaded.
    attached: bool,
    /// The initialisation pass that last visited the module.
    visit: u32,
    /// Loaded with DONT_RESOLVE_DLL_REFERENCES: never bound or initialised.
    no_resolve: bool,
    pub thread_calls: bool,
    /// The modules this one holds a reference to (its imports and the
    /// targets of its forwarders), each once.
    deps: Vec<*mut Module>,
    tls: Option<StaticTls>,
    /// The full path, NUL-terminated (the UNICODE_STRINGs point into it).
    path: Vec<u16>,
}

const LDRP_IMAGE_DLL: u32 = 0x0000_0004;
const LDRP_ENTRY_PROCESSED: u32 = 0x0000_4000;
const LDRP_PROCESS_ATTACH_CALLED: u32 = 0x0008_0000;

/// An image as mapped in this process.
struct Mapped {
    base: usize,
    size: u32,
}

impl ImageMem for Mapped {
    fn size(&self) -> u32 {
        self.size
    }
    fn read(&self, rva: u32, buf: &mut [u8]) -> Result<(), PeError> {
        if u64::from(rva) + buf.len() as u64 > u64::from(self.size) {
            return Err(PeError::OutOfBounds);
        }
        // SAFETY: inside the mapped image.
        unsafe { ptr::copy_nonoverlapping((self.base + rva as usize) as *const u8, buf.as_mut_ptr(), buf.len()) };
        Ok(())
    }
    fn write(&mut self, rva: u32, buf: &[u8]) -> Result<(), PeError> {
        if u64::from(rva) + buf.len() as u64 > u64::from(self.size) {
            return Err(PeError::OutOfBounds);
        }
        // SAFETY: inside the mapped image (the caller made it writable).
        unsafe { ptr::copy_nonoverlapping(buf.as_ptr(), (self.base + rva as usize) as *mut u8, buf.len()) };
        Ok(())
    }
}

fn headers_at(base: usize) -> Result<pe::Headers, i32> {
    // The headers fit in the first page of a mapped image.
    // SAFETY: a mapped image's first page is readable.
    let first = unsafe { core::slice::from_raw_parts(base as *const u8, 0x1000) };
    pe::parse_headers(first).map_err(|_| STATUS_INVALID_IMAGE_FORMAT)
}

struct State {
    ldr: *mut LdrData,
    /// Modules in load order.
    modules: Vec<*mut Module>,
    /// Modules in the order they were initialised.
    init_order: Vec<*mut Module>,
    exe: *mut Module,
    /// Modules by static TLS index (null = a free index).
    tls_modules: Vec<*mut Module>,
    shutting_down: bool,
    /// Counts initialisation passes (see `initialize`).
    init_pass: u32,
}

struct Shared(UnsafeCell<State>);
// SAFETY: every access holds LOADER_LOCK.
unsafe impl Sync for Shared {}

static STATE: Shared = Shared(UnsafeCell::new(State {
    ldr: ptr::null_mut(),
    modules: Vec::new(),
    init_order: Vec::new(),
    exe: ptr::null_mut(),
    tls_modules: Vec::new(),
    shutting_down: false,
    init_pass: 0,
}));
pub static LOADER_LOCK: Lock = Lock::new();
static STARTED: AtomicBool = AtomicBool::new(false);
static INITIALIZED: AtomicBool = AtomicBool::new(false);
/// Threads that went through LdrInitializeThunk and have not exited.
pub static THREADS: AtomicUsize = AtomicUsize::new(0);

/// The loader state. Callers hold LOADER_LOCK.
fn state() -> &'static mut State {
    // SAFETY: serialised by LOADER_LOCK (asserted in debug builds).
    debug_assert!(LOADER_LOCK.held_by_me());
    unsafe { &mut *STATE.0.get() }
}

/// True for the first thread of the process (the one that initialises it).
pub fn claim_process_init() -> bool {
    !STARTED.swap(true, Ordering::AcqRel)
}

pub fn process_initialized() -> bool {
    INITIALIZED.load(Ordering::Acquire)
}

unsafe extern "C" {
    static __ImageBase: u8;
}

fn lower(c: u16) -> u16 {
    if (0x41..=0x5A).contains(&c) { c + 0x20 } else { c }
}

fn eq_ignore_case(a: &[u16], b: &[u16]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(&x, &y)| lower(x) == lower(y))
}

fn utf16(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

/// The file-name part of a path.
fn file_part(p: &[u16]) -> &[u16] {
    let start = p.iter().rposition(|&c| c == u16::from(b'\\') || c == u16::from(b'/')).map_or(0, |i| i + 1);
    &p[start..]
}

/// A DLL name as the loader compares it: file part, lower case, with an
/// extension (".dll" when it has none), API set names resolved.
fn canonical(name: &[u16]) -> Vec<u16> {
    let file = file_part(name);
    let mut n: Vec<u16> = file.iter().map(|&c| lower(c)).collect();
    if !n.contains(&u16::from(b'.')) {
        n.extend(utf16(".dll"));
    }
    let ascii: Option<alloc::string::String> = n.iter().map(|&c| char::from_u32(u32::from(c)).filter(char::is_ascii)).collect();
    if let Some(dll) = ascii.as_deref().and_then(opos_rtl::apiset::resolve) {
        return utf16(dll);
    }
    n
}

fn new_module(base: usize, path: Vec<u16>, pinned: bool) -> Result<*mut Module, i32> {
    let h = headers_at(base)?;
    let mut path = path;
    path.push(0);
    let len = path.len() - 1;
    let name_at = len - file_part(&path[..len]).len();
    let m = Box::new(Module {
        load_links: ListEntry::empty(),
        memory_links: ListEntry::empty(),
        init_links: ListEntry::empty(),
        base,
        entry: if h.entry_rva == 0 { 0 } else { base + h.entry_rva as usize },
        size: h.size_of_image,
        full_name: UnicodeString { length: 0, maximum: 0, buffer: ptr::null_mut() },
        base_name: UnicodeString { length: 0, maximum: 0, buffer: ptr::null_mut() },
        flags: if h.is_dll() { LDRP_IMAGE_DLL } else { 0 },
        obsolete_load_count: 1,
        tls_index: 0,
        hash_links: ListEntry::empty(),
        timestamp: h.timestamp,
        _windows: [0; 0x120 - 0x84],
        refs: if pinned { u32::MAX } else { 1 },
        dll: h.is_dll(),
        initialized: false,
        attached: false,
        visit: 0,
        no_resolve: false,
        thread_calls: true,
        deps: Vec::new(),
        tls: None,
        path,
    });
    let m = Box::into_raw(m);
    // SAFETY: a fresh module; its path buffer does not move from here on.
    unsafe {
        let buf = (*m).path.as_mut_ptr();
        (*m).full_name = UnicodeString { length: (len * 2) as u16, maximum: (len * 2 + 2) as u16, buffer: buf };
        (*m).base_name = UnicodeString { length: ((len - name_at) * 2) as u16, maximum: ((len - name_at) * 2 + 2) as u16, buffer: buf.add(name_at) };
        let st = state();
        let ldr = st.ldr;
        ListEntry::push_back(&raw mut (*ldr).load_order, &raw mut (*m).load_links);
        ListEntry::push_back(&raw mut (*ldr).memory_order, &raw mut (*m).memory_links);
        st.modules.push(m);
    }
    let (rva, size) = h.dir(pe::DIR_EXCEPTION);
    publish_image(base, h.size_of_image, rva, size);
    Ok(m)
}

/// The OBJECT_ATTRIBUTES of a name (case-insensitive).
#[repr(C)]
struct ObjectAttributes {
    length: u32,
    root: usize,
    name: *const UnicodeString,
    attributes: u32,
    security: usize,
    qos: usize,
}

fn attributes(name: &UnicodeString) -> ObjectAttributes {
    ObjectAttributes { length: 48, root: 0, name, attributes: 0x40, security: 0, qos: 0 }
}

fn counted(s: &mut Vec<u16>) -> UnicodeString {
    UnicodeString { length: (s.len() * 2) as u16, maximum: (s.len() * 2) as u16, buffer: s.as_mut_ptr() }
}

/// Maps a section into this process; returns the base.
fn map_section(section: usize) -> Result<usize, i32> {
    let mut base = 0usize;
    let mut size = 0usize;
    // SAFETY: valid out pointers; our own process. ViewShare = 1,
    // PAGE_EXECUTE_WRITECOPY = 0x80.
    let s = unsafe { NtMapViewOfSection(section, CURRENT_PROCESS, &raw mut base as usize, 0, 0, 0, &raw mut size as usize, 1, 0, 0x80) };
    // SAFETY: our own handle.
    unsafe { NtClose(section) };
    if s < 0 { Err(s) } else { Ok(base) }
}

/// Maps the system DLL `name`.
fn map_known(name: &[u16]) -> Result<usize, i32> {
    let mut full = utf16("\\KnownDlls\\");
    full.extend_from_slice(name);
    let us = counted(&mut full);
    let oa = attributes(&us);
    let mut h = 0usize;
    // SAFETY: valid pointers. SECTION_MAP_READ | MAP_EXECUTE | QUERY.
    let s = unsafe { NtOpenSection(&raw mut h as usize, 0x000D, &raw const oa as usize) };
    if s < 0 {
        return Err(s);
    }
    map_section(h)
}

/// Maps the image file at DOS path `path`.
fn map_file(path: &[u16]) -> Result<usize, i32> {
    let mut nt = utf16("\\??\\");
    nt.extend_from_slice(path);
    let us = counted(&mut nt);
    let oa = attributes(&us);
    let mut file = 0usize;
    let mut iosb = [0usize; 2];
    // SAFETY: valid pointers. SYNCHRONIZE | FILE_EXECUTE | FILE_READ_DATA;
    // share read and delete; FILE_OPEN; synchronous, not a directory.
    let s = unsafe { NtCreateFile(&raw mut file as usize, 0x0010_0021, &raw const oa as usize, iosb.as_mut_ptr() as usize, 0, 0, 0x5, 1, 0x60, 0, 0) };
    if s < 0 {
        return Err(s);
    }
    let mut section = 0usize;
    // SAFETY: valid pointers. SECTION_ALL_ACCESS, PAGE_EXECUTE, SEC_IMAGE.
    let s = unsafe { NtCreateSection(&raw mut section as usize, 0x000F_001F, 0, 0, 0x10, 0x0100_0000, file) };
    // SAFETY: our own handle (the section keeps the file open).
    unsafe { NtClose(file) };
    if s < 0 {
        return Err(s);
    }
    map_section(section)
}

/// The directory of the program (with a trailing backslash).
fn program_dir() -> Vec<u16> {
    // SAFETY: the process parameters are set up by the kernel.
    let image: UnicodeString = unsafe { teb::get(teb::process_parameters(), PP::IMAGE_PATH_NAME) };
    // SAFETY: as above.
    let p = unsafe { image.units() };
    let n = p.len() - file_part(p).len();
    p[..n].to_vec()
}

/// The current directory, with a trailing backslash.
pub fn current_dir() -> Vec<u16> {
    // SAFETY: as above.
    let cd: UnicodeString = unsafe { teb::get(teb::process_parameters(), PP::CURRENT_DIRECTORY) };
    // SAFETY: as above.
    let mut d = unsafe { cd.units() }.to_vec();
    if d.last().is_some_and(|&c| c != u16::from(b'\\')) {
        d.push(u16::from(b'\\'));
    }
    d
}

/// The directories on PATH.
fn path_dirs() -> Vec<Vec<u16>> {
    let mut out = Vec::new();
    // SAFETY: the environment block is a double-NUL-terminated list.
    let mut e: *const u16 = unsafe { teb::get(teb::process_parameters(), PP::ENVIRONMENT) };
    if e.is_null() {
        return out;
    }
    loop {
        // SAFETY: inside the environment block.
        let len = unsafe { crate::crt::wcslen(e) };
        if len == 0 {
            break;
        }
        // SAFETY: `len` units.
        let var = unsafe { core::slice::from_raw_parts(e, len) };
        if var.len() > 5 && eq_ignore_case(&var[..5], &utf16("PATH=")) {
            for d in var[5..].split(|&c| c == u16::from(b';')).filter(|d| !d.is_empty()) {
                let mut d = d.to_vec();
                if d.last() != Some(&u16::from(b'\\')) {
                    d.push(u16::from(b'\\'));
                }
                out.push(d);
            }
        }
        // SAFETY: the next variable follows the terminator.
        e = unsafe { e.add(len + 1) };
    }
    out
}

/// Finds an already-loaded module by canonical name.
fn find_loaded(name: &[u16]) -> Option<*mut Module> {
    state().modules.iter().copied().find(|&m| {
        // SAFETY: live modules.
        let n = unsafe { (*m).base_name.units() };
        eq_ignore_case(n, name)
    })
}

fn is_system(name: &[u16]) -> bool {
    SYSTEM_ONLY.iter().any(|s| eq_ignore_case(&utf16(s), name))
}

const BS: u16 = b'\\' as u16;
const SLASH: u16 = b'/' as u16;
const COLON: u16 = b':' as u16;
const DOT: u16 = b'.' as u16;

/// Where a DLL named without a full path is looked for.
pub enum Search {
    /// The program's directory, the system DLLs, the current directory,
    /// then PATH.
    Default,
    /// Only these places, in order (a search path from kernel32's
    /// LoadLibraryEx flags, SetDllDirectory and friends).
    Places(Vec<Place>),
}

#[derive(Clone)]
pub enum Place {
    /// A directory, with a trailing backslash.
    Dir(Vec<u16>),
    /// The system DLLs ("C:\Windows\System32").
    System,
}

fn with_backslash(mut d: Vec<u16>) -> Vec<u16> {
    if d.last().is_some_and(|&c| c != BS) {
        d.push(BS);
    }
    d
}

/// True if `dir` (with or without a trailing backslash) is the system
/// directory.
fn is_system_dir(dir: &[u16]) -> bool {
    let sys = utf16(SYSTEM_DIR);
    let d = dir.strip_suffix(&[BS]).unwrap_or(dir);
    eq_ignore_case(d, &sys[..sys.len() - 1])
}

impl Search {
    /// A DllPath as LdrLoadDll gets it: NULL for the default search, else
    /// directories separated by `;`, NUL-terminated (the system directory
    /// standing for the system DLLs).
    ///
    /// # Safety
    /// `path` is NULL or a NUL-terminated string.
    pub unsafe fn from_dll_path(path: *const u16) -> Search {
        if path.is_null() {
            return Search::Default;
        }
        // SAFETY: the caller's contract.
        let s = unsafe { core::slice::from_raw_parts(path, crate::crt::wcslen(path)) };
        Search::Places(s.split(|&c| c == u16::from(b';')).filter(|d| !d.is_empty()).map(|d| if is_system_dir(d) { Place::System } else { Place::Dir(with_backslash(d.to_vec())) }).collect())
    }

    fn places(&self) -> Vec<Place> {
        match self {
            Search::Places(p) => p.clone(),
            Search::Default => {
                let mut v = alloc::vec![Place::Dir(program_dir()), Place::System, Place::Dir(current_dir())];
                v.extend(path_dirs().into_iter().map(Place::Dir));
                v
            }
        }
    }
}

/// `p` with `.` and `..` components resolved (never above its root: the
/// drive, or `\\server\share`).
fn normalize(p: &[u16]) -> Vec<u16> {
    let (root_len, unc) = if p.len() >= 2 && p[1] == COLON {
        (2, false)
    } else if p.starts_with(&[BS, BS]) {
        (2, true)
    } else {
        (0, false)
    };
    let mut parts: Vec<&[u16]> = Vec::new();
    let mut fixed = 0; // UNC server and share stay
    for c in p[root_len..].split(|&c| c == BS).filter(|c| !c.is_empty()) {
        if unc && fixed < 2 {
            parts.push(c);
            fixed += 1;
        } else if c == [DOT] {
        } else if c == [DOT, DOT] {
            if parts.len() > fixed {
                parts.pop();
            }
        } else {
            parts.push(c);
        }
    }
    let mut out = p[..root_len].to_vec();
    for (i, c) in parts.iter().enumerate() {
        if i > 0 || !unc {
            out.push(BS);
        }
        out.extend_from_slice(c);
    }
    out
}

/// A file part with ".dll" added when it has no extension.
fn with_extension(file: &[u16]) -> Vec<u16> {
    let mut f = file.to_vec();
    if !f.contains(&DOT) {
        f.extend(utf16(".dll"));
    }
    f
}

/// One place `load` tries.
enum Candidate {
    /// A system DLL (by canonical name).
    Known,
    /// A file at this full path.
    File(Vec<u16>),
}

/// Where DLL `name` (separators already backslashes) may be, in order.
fn candidates(name: &[u16], canon: &[u16], search: &Search) -> Vec<Candidate> {
    let has_dir = name.contains(&BS) || name.contains(&COLON);
    let file = |p: Vec<u16>| {
        let p = normalize(&p);
        let dir = &p[..p.len() - file_part(&p).len()];
        // A system DLL named by its full path.
        if is_system_dir(dir) && eq_ignore_case(&canonical(file_part(&p)), canon) { Candidate::Known } else { Candidate::File(p) }
    };
    let mut out = Vec::new();
    if !has_dir {
        if is_system(canon) {
            out.push(Candidate::Known);
            return out;
        }
        for place in search.places() {
            out.push(match place {
                Place::System => Candidate::Known,
                Place::Dir(mut d) => {
                    d.extend(with_extension(name));
                    Candidate::File(d)
                }
            });
        }
        return out;
    }
    let dir_len = name.len() - file_part(name).len();
    let mut full = name[..dir_len].to_vec();
    full.extend(with_extension(file_part(name)));
    let absolute = (full.len() >= 3 && full[1] == COLON && full[2] == BS) || full.starts_with(&[BS, BS]);
    if absolute {
        out.push(file(full));
    } else if full.first() == Some(&BS) {
        // Relative to the root of the current drive.
        let mut p = current_dir()[..2].to_vec();
        p.extend_from_slice(&full);
        out.push(file(p));
    } else if full.starts_with(&[DOT, BS]) || full.starts_with(&[DOT, DOT, BS]) || (full.len() >= 2 && full[1] == COLON) {
        // ".\x", "..\x" (and "C:x"): the current directory only, as on
        // Windows.
        let mut p = current_dir();
        p.extend_from_slice(if full.len() >= 2 && full[1] == COLON { &full[2..] } else { &full[..] });
        out.push(file(p));
    } else {
        // "dir\x.dll": looked for in every directory of the search.
        for place in search.places() {
            if let Place::Dir(mut d) = place {
                d.extend_from_slice(&full);
                out.push(file(d));
            }
        }
    }
    out
}

/// A loaded module whose full path is `path`.
fn find_loaded_path(path: &[u16]) -> Option<*mut Module> {
    state().modules.iter().copied().find(|&m| {
        // SAFETY: live modules.
        eq_ignore_case(unsafe { (*m).full_name.units() }, path)
    })
}

/// A loaded module named with a path (`name` holds a separator), as
/// LdrGetDllHandle finds it on Windows: the name (".dll" added when its
/// file part has no extension) is made a full path, a relative one in each
/// place of the default search in turn, the first file that exists
/// counting; the module is the one loaded from that full path. A file of
/// the same name elsewhere is another file, not the module.
fn find_loaded_by_path(name: &[u16]) -> Option<*mut Module> {
    let name: Vec<u16> = name.iter().map(|&c| if c == SLASH { BS } else { c }).collect();
    let dir_len = name.len() - file_part(&name).len();
    let mut rel = name[..dir_len].to_vec();
    rel.extend(with_extension(file_part(&name)));
    let absolute = (rel.len() >= 3 && rel[1] == COLON && rel[2] == BS) || rel.starts_with(&[BS, BS]);
    let full: Vec<Vec<u16>> = if absolute {
        alloc::vec![normalize(&rel)]
    } else if rel.first() == Some(&BS) {
        // Relative to the root of the current drive.
        let mut p = current_dir()[..2].to_vec();
        p.extend_from_slice(&rel);
        alloc::vec![normalize(&p)]
    } else {
        Search::Default
            .places()
            .into_iter()
            .map(|place| {
                let mut d = match place {
                    Place::Dir(d) => d,
                    Place::System => utf16(SYSTEM_DIR),
                };
                d.extend_from_slice(&rel);
                normalize(&d)
            })
            .collect()
    };
    for p in full {
        if let Some(m) = find_loaded_path(&p) {
            return Some(m);
        }
        if file_exists(&p) {
            return None;
        }
    }
    None
}

/// The full path of the file `load` would map for `name`: for kernel32's
/// data-file loads. None if there is no such file.
pub fn find_file(name: &[u16], search: &Search) -> Option<Vec<u16>> {
    let name: Vec<u16> = name.iter().map(|&c| if c == SLASH { BS } else { c }).collect();
    let canon = canonical(&name);
    candidates(&name, &canon, search).into_iter().find_map(|c| {
        let path = match c {
            Candidate::File(p) => p,
            Candidate::Known => utf16(SYSTEM_DIR).into_iter().chain(canon.iter().copied()).collect(),
        };
        file_exists(&path).then_some(path)
    })
}

fn file_exists(path: &[u16]) -> bool {
    let mut nt = utf16("\\??\\");
    nt.extend_from_slice(path);
    let us = counted(&mut nt);
    let oa = attributes(&us);
    let mut file = 0usize;
    let mut iosb = [0usize; 2];
    // SAFETY: valid pointers. FILE_READ_ATTRIBUTES | SYNCHRONIZE; share
    // everything; FILE_OPEN; synchronous, not a directory.
    let s = unsafe { NtCreateFile(&raw mut file as usize, 0x0010_0080, &raw const oa as usize, iosb.as_mut_ptr() as usize, 0, 0, 0x7, 1, 0x60, 0, 0) };
    if s >= 0 {
        // SAFETY: our own handle.
        unsafe { NtClose(file) };
    }
    s >= 0
}

/// Loads DLL `name` (and everything it imports, looked for with
/// `search`); returns its module with one more reference. Without
/// `resolve` (DONT_RESOLVE_DLL_REFERENCES) a newly mapped module gets no
/// imports, no TLS and no DllMain, ever.
pub fn load(name: &[u16], search: &Search) -> Result<*mut Module, i32> {
    load_with(name, search, true)
}

pub fn load_with(name: &[u16], search: &Search, resolve: bool) -> Result<*mut Module, i32> {
    let name: Vec<u16> = name.iter().map(|&c| if c == SLASH { BS } else { c }).collect();
    let canon = canonical(&name);
    let addref = |m: *mut Module| {
        // SAFETY: a live module (a pinned one stays pinned).
        unsafe { (*m).refs = (*m).refs.saturating_add(1) };
        Ok(m)
    };
    let has_dir = name.contains(&BS) || name.contains(&COLON);
    if !has_dir {
        if let Some(m) = find_loaded(&canon) {
            return addref(m);
        }
    }
    // (base, full path, a system DLL)
    let mut mapped: Option<(usize, Vec<u16>, bool)> = None;
    for c in candidates(&name, &canon, search) {
        match c {
            Candidate::Known => {
                // A program's own DLL of the same name is another one: a
                // mod's dxgi.dll loads the system's by its full path.
                let mut p = utf16(SYSTEM_DIR);
                p.extend_from_slice(&canon);
                if let Some(m) = find_loaded_path(&p) {
                    return addref(m);
                }
                if let Ok(b) = map_known(&canon) {
                    mapped = Some((b, p, true));
                    break;
                }
            }
            Candidate::File(p) => {
                if let Some(m) = find_loaded_path(&p) {
                    return addref(m);
                }
                match map_file(&p) {
                    Ok(b) => {
                        mapped = Some((b, p, false));
                        break;
                    }
                    // The file is there, but is no image: the search ends.
                    Err(STATUS_INVALID_IMAGE_FORMAT) => return Err(STATUS_INVALID_IMAGE_FORMAT),
                    Err(_) => {}
                }
            }
        }
    }
    let Some((base, path, system)) = mapped else {
        let shown: alloc::string::String = char::decode_utf16(name.iter().copied()).map(|c| c.unwrap_or('?')).collect();
        opos_dllrt::log(format_args!("loader: {shown} not found"));
        return Err(STATUS_DLL_NOT_FOUND);
    };
    let m = match new_module(base, path, system) {
        Ok(m) => m,
        Err(e) => {
            unmap(base);
            return Err(e);
        }
    };
    if !resolve {
        // SAFETY: a fresh module.
        unsafe { (*m).no_resolve = true };
        return Ok(m);
    }
    if let Err(e) = bind(m, search) {
        // Undone completely: the module and what it loaded for itself.
        release(m);
        return Err(e);
    }
    Ok(m)
}

fn unmap(base: usize) {
    // SAFETY: a view this process mapped.
    unsafe { NtUnmapViewOfSection(CURRENT_PROCESS, base) };
}

/// Drops one reference to `m`; unloads it when none are left.
pub fn release(m: *mut Module) {
    // SAFETY: a live module.
    unsafe {
        if (*m).refs == u32::MAX {
            return;
        }
        (*m).refs = (*m).refs.saturating_sub(1);
        if (*m).refs != 0 {
            return;
        }
    }
    unload(m);
}

/// Unloads `m` (no references left): DLL_PROCESS_DETACH if it was
/// attached, out of the lists, its own references dropped, unmapped.
fn unload(m: *mut Module) {
    // SAFETY: a live module, unlinked and freed here once.
    unsafe {
        if (*m).attached && !state().shutting_down {
            // As on Windows: TLS callbacks first, for every reason.
            tls_callbacks(m, DLL_PROCESS_DETACH);
            dll_main(m, DLL_PROCESS_DETACH, 0);
        }
        let st = state();
        st.modules.retain(|&x| x != m);
        st.init_order.retain(|&x| x != m);
        ListEntry::unlink(&raw mut (*m).load_links);
        ListEntry::unlink(&raw mut (*m).memory_links);
        ListEntry::unlink(&raw mut (*m).init_links);
        if (*m).tls.is_some() {
            free_tls_index(m);
        }
        let deps = core::mem::take(&mut (*m).deps);
        for d in deps {
            release(d);
        }
        unpublish_image((*m).base);
        unmap((*m).base);
        drop(Box::from_raw(m));
    }
}

/// Makes `[at, at+len)` writable; returns what to restore.
fn unprotect(at: usize, len: usize) -> Option<(usize, usize, u32)> {
    let mut base = at;
    let mut size = len;
    let mut old = 0u32;
    // SAFETY: valid pointers; our own image. PAGE_READWRITE = 4.
    let s = unsafe { NtProtectVirtualMemory(CURRENT_PROCESS, &raw mut base as usize, &raw mut size as usize, 4, &raw mut old as usize) };
    (s >= 0).then_some((at, len, old))
}

fn reprotect(r: Option<(usize, usize, u32)>) {
    if let Some((at, len, old)) = r {
        let mut base = at;
        let mut size = len;
        let mut prev = 0u32;
        // SAFETY: as above.
        unsafe { NtProtectVirtualMemory(CURRENT_PROCESS, &raw mut base as usize, &raw mut size as usize, old as usize, &raw mut prev as usize) };
    }
}

/// Records `m`'s static TLS, then links its imports. (The TLS index comes
/// first so that the program gets index 0, as on Windows.)
fn bind(m: *mut Module, search: &Search) -> Result<(), i32> {
    // SAFETY: a live module.
    let (base, size) = unsafe { ((*m).base, (*m).size) };
    let h = headers_at(base)?;
    let img = Mapped { base, size };
    let bad = |_| STATUS_INVALID_IMAGE_FORMAT;
    let (trva, tsize) = h.dir(pe::DIR_TLS);
    if tsize >= 40 {
        let va = |off: u32| img.read_u64(trva + off).map(|v| v as usize).map_err(bad);
        let tls = StaticTls { start: va(0)?, end: va(8)?, index: va(16)?, callbacks: va(24)?, zero_fill: img.read_u32(trva + 32).map_err(bad)? as usize };
        if tls.end < tls.start || tls.end - tls.start > (64 << 20) || tls.zero_fill > (64 << 20) {
            return Err(STATUS_INVALID_IMAGE_FORMAT);
        }
        let index = new_tls_index(m, tls)?;
        // SAFETY: AddressOfIndex points into the module's data.
        if tls.index != 0 {
            let w = unprotect_slot(tls.index, true);
            unsafe { (tls.index as *mut u32).write_unaligned(index as u32) };
            reprotect(w);
        }
    }
    let (irva, isize) = h.dir(pe::DIR_IMPORT);
    if isize != 0 {
        let iat = h.dir(pe::DIR_IAT);
        let guard = if iat.1 != 0 { unprotect(base + iat.0 as usize, iat.1 as usize) } else { None };
        let result = bind_imports(m, &img, irva, iat.1 == 0, search);
        reprotect(guard);
        result?;
    }
    Ok(())
}

/// Links the imports described at `irva`. `each_slot`: no IAT directory,
/// so each slot is made writable on its own.
fn bind_imports(m: *mut Module, img: &Mapped, irva: u32, each_slot: bool, search: &Search) -> Result<(), i32> {
    let bad = |_| STATUS_INVALID_IMAGE_FORMAT;
    let mut d = irva;
    loop {
        let name_rva = img.read_u32(d.checked_add(12).ok_or(STATUS_INVALID_IMAGE_FORMAT)?).map_err(bad)?;
        let first = img.read_u32(d + 16).map_err(bad)?;
        if name_rva == 0 && first == 0 {
            return Ok(());
        }
        let lookup = match img.read_u32(d).map_err(bad)? {
            0 => first,
            l => l,
        };
        let dll_name: Vec<u16> = pe::read_name(img, name_rva).map_err(bad)?.iter().map(|&b| u16::from(b)).collect();
        let dep = load(&dll_name, search)?;
        add_dep(m, dep);
        let mut k = 0u32;
        loop {
            let at = lookup.checked_add(8 * k).ok_or(STATUS_INVALID_IMAGE_FORMAT)?;
            let entry = img.read_u64(at).map_err(bad)?;
            if entry == 0 {
                break;
            }
            let addr = if entry >> 63 != 0 {
                resolve(m, dep, Target::Ordinal((entry & 0xFFFF) as u32), 0)?
            } else {
                let at = (entry & 0x7FFF_FFFF) as u32;
                let hint = u32::from(img.read_u16(at).map_err(bad)?);
                let name = pe::read_name(img, at.checked_add(2).ok_or(STATUS_INVALID_IMAGE_FORMAT)?).map_err(bad)?;
                resolve(m, dep, Target::Name(&name), hint)?
            };
            let slot = first.checked_add(8 * k).ok_or(STATUS_INVALID_IMAGE_FORMAT)?;
            let w = unprotect_slot(img.base + slot as usize, each_slot);
            let mut im = Mapped { base: img.base, size: img.size };
            let r = im.write(slot, &(addr as u64).to_le_bytes()).map_err(bad);
            reprotect(w);
            r?;
            k += 1;
        }
        d += 20;
    }
}

/// Records that `m` holds a reference to `dep` (taken by the caller):
/// each module holds one reference to each of its dependencies.
fn add_dep(m: *mut Module, dep: *mut Module) {
    // SAFETY: live modules.
    unsafe {
        if dep == m || (*m).deps.contains(&dep) {
            release(dep);
        } else {
            (*m).deps.push(dep);
        }
    }
}

/// An index whose blocks could not be taken back from every thread: never
/// given out again.
const RETIRED: *mut Module = 1 as *mut Module;
/// ProcessTlsInformation (see the kernel's NtSetInformationProcess).
const PROCESS_TLS_INFORMATION: usize = 35;
const TLS_REPLACE_INDEX: u32 = 0;
const TLS_REPLACE_VECTOR: u32 = 1;
const STATUS_BUFFER_TOO_SMALL: i32 = 0xC000_0023u32 as i32;

/// Set once the first thread has its TLS vector: from then on a new TLS
/// index needs a block in every thread that has one.
static VECTORS: AtomicBool = AtomicBool::new(false);

/// Gives `m` (with static TLS `tls`) a TLS index: a free one, or a new one
/// at the end of every thread's vector.
fn new_tls_index(m: *mut Module, tls: StaticTls) -> Result<usize, i32> {
    let st = state();
    let index = st.tls_modules.iter().position(|p| p.is_null()).unwrap_or(st.tls_modules.len());
    if index > usize::from(u16::MAX) {
        return Err(STATUS_NO_MEMORY);
    }
    let appended = index == st.tls_modules.len();
    if VECTORS.load(Ordering::Acquire) {
        // Every thread that already has a vector gets a block too (as on
        // Windows since Vista); threads that start later make theirs.
        let op = if appended { TLS_REPLACE_VECTOR } else { TLS_REPLACE_INDEX };
        tls_everywhere(op, index as u32, Some(tls))?;
    }
    if appended {
        st.tls_modules.push(m);
    } else {
        st.tls_modules[index] = m;
    }
    // SAFETY: a live module.
    unsafe {
        (*m).tls_index = index as u16;
        (*m).tls = Some(tls);
    }
    Ok(index)
}

/// Gives up `m`'s TLS index (the module is being unloaded): every
/// thread's block for it is taken back and freed.
fn free_tls_index(m: *mut Module) {
    let st = state();
    // SAFETY: a live module.
    let i = usize::from(unsafe { (*m).tls_index });
    if st.tls_modules.get(i) != Some(&m) {
        return;
    }
    let cleared = !VECTORS.load(Ordering::Acquire) || tls_everywhere(TLS_REPLACE_INDEX, i as u32, None).is_ok();
    st.tls_modules[i] = if cleared { ptr::null_mut() } else { RETIRED };
}

/// A fresh TLS block for `t` (its template, then zeros).
fn new_block(t: &StaticTls) -> *mut u8 {
    let len = t.end - t.start + t.zero_fill;
    let b = heap::RtlAllocateHeap(teb::process_heap(), heap::HEAP_ZERO_MEMORY, len.max(1));
    if !b.is_null() {
        // SAFETY: the template lies in the module's image.
        unsafe { ptr::copy_nonoverlapping(t.start as *const u8, b, t.end - t.start) };
    }
    b
}

/// A TLS vector of `n` slots (zeroed), its length kept in a hidden slot
/// just before it.
fn new_vector(n: usize) -> *mut usize {
    let raw = heap::RtlAllocateHeap(teb::process_heap(), heap::HEAP_ZERO_MEMORY, 8 * (n + 1)) as *mut usize;
    if raw.is_null() {
        return raw;
    }
    // SAFETY: `raw` has n + 1 slots.
    unsafe {
        raw.write(n);
        raw.add(1)
    }
}

fn free_vector(v: *mut usize) {
    if !v.is_null() {
        // SAFETY: a vector from `new_vector`: its real start.
        heap::RtlFreeHeap(teb::process_heap(), 0, unsafe { v.sub(1) } as *mut u8);
    }
}

/// THREAD_TLS_INFORMATION.
#[repr(C)]
#[derive(Clone, Copy)]
struct ThreadTls {
    flags: u32,
    new: usize,
    old: usize,
    thread_id: usize,
}

/// An old vector taken from a running thread, freed when that thread ends
/// (it may still be reading it at the moment it is replaced).
struct Retired {
    thread_id: usize,
    vector: *mut usize,
}

struct RetiredList(UnsafeCell<Vec<Retired>>);
// SAFETY: every access holds LOADER_LOCK.
unsafe impl Sync for RetiredList {}
static RETIRED_VECTORS: RetiredList = RetiredList(UnsafeCell::new(Vec::new()));

/// Frees the current thread's retired vectors.
fn free_retired_vectors() {
    let me = teb::thread_id();
    // SAFETY: under the loader lock.
    let list = unsafe { &mut *RETIRED_VECTORS.0.get() };
    list.retain(|r| {
        if r.thread_id == me {
            free_vector(r.vector);
            false
        } else {
            true
        }
    });
}

/// Frees what `tls_everywhere` prepared for an entry the kernel did not use.
fn free_entry(op: u32, index: u32, e: &ThreadTls) {
    if e.new == 0 {
        return;
    }
    if op == TLS_REPLACE_VECTOR {
        let v = e.new as *mut usize;
        // SAFETY: our vector; its block for `index`.
        heap::RtlFreeHeap(teb::process_heap(), 0, unsafe { v.add(index as usize).read() } as *mut u8);
        free_vector(v);
    } else {
        heap::RtlFreeHeap(teb::process_heap(), 0, e.new as *mut u8);
    }
}

/// One entry for `tls_everywhere`: a fresh block for `tls` (none without),
/// in a new vector of `index + 1` slots for `TLS_REPLACE_VECTOR`. None when
/// memory ran out.
fn prepare_entry(op: u32, index: u32, tls: Option<&StaticTls>) -> Option<ThreadTls> {
    let block = tls.map_or(ptr::null_mut(), new_block);
    if tls.is_some() && block.is_null() {
        return None;
    }
    let new = if op == TLS_REPLACE_VECTOR {
        let v = new_vector(index as usize + 1);
        if v.is_null() {
            heap::RtlFreeHeap(teb::process_heap(), 0, block);
            return None;
        }
        // SAFETY: `v` has index + 1 slots.
        unsafe { v.add(index as usize).write(block as usize) };
        v as usize
    } else {
        block as usize
    };
    Some(ThreadTls { flags: 0, new, old: 0, thread_id: 0 })
}

/// Changes TLS index `index` in every thread that has a TLS vector:
/// `TLS_REPLACE_VECTOR` makes each vector one longer, with a block for
/// `tls` at `index` (the end); `TLS_REPLACE_INDEX` puts a fresh block for
/// `tls` at `index` (or none, freeing the thread's block, when `tls` is
/// None).
fn tls_everywhere(op: u32, index: u32, tls: Option<StaticTls>) -> Result<(), i32> {
    let mut count = THREADS.load(Ordering::Acquire) + 4;
    loop {
        let mut entries: Vec<ThreadTls> = Vec::new();
        if entries.try_reserve_exact(count).is_err() {
            return Err(STATUS_NO_MEMORY);
        }
        for _ in 0..count {
            match prepare_entry(op, index, tls.as_ref()) {
                Some(e) => entries.push(e),
                None => {
                    for e in &entries {
                        free_entry(op, index, e);
                    }
                    return Err(STATUS_NO_MEMORY);
                }
            }
        }
        // PROCESS_TLS_INFORMATION: a 16-byte header, then the entries.
        let mut info: Vec<u8> = alloc::vec![0u8; 16 + 32 * count];
        info[4..8].copy_from_slice(&op.to_le_bytes());
        info[8..12].copy_from_slice(&(count as u32).to_le_bytes());
        info[12..16].copy_from_slice(&index.to_le_bytes());
        // SAFETY: the buffer has room for `count` entries.
        unsafe { ptr::copy_nonoverlapping(entries.as_ptr() as *const u8, info.as_mut_ptr().add(16), 32 * count) };
        // SAFETY: a valid buffer of that length.
        let s = unsafe { NtSetInformationProcess(CURRENT_PROCESS, PROCESS_TLS_INFORMATION, info.as_mut_ptr() as usize, info.len()) };
        if s == STATUS_BUFFER_TOO_SMALL {
            for e in &entries {
                free_entry(op, index, e);
            }
            count = u32::from_le_bytes([info[8], info[9], info[10], info[11]]) as usize + 4;
            continue;
        }
        // SAFETY: as above (the kernel wrote the entries back).
        unsafe { ptr::copy_nonoverlapping(info.as_ptr().add(16), entries.as_mut_ptr() as *mut u8, 32 * count) };
        for e in &entries {
            if e.flags == 0 || s < 0 {
                free_entry(op, index, e);
            } else if e.old != 0 {
                if op == TLS_REPLACE_VECTOR {
                    // SAFETY: under the loader lock.
                    unsafe { (*RETIRED_VECTORS.0.get()).push(Retired { thread_id: e.thread_id, vector: e.old as *mut usize }) };
                } else {
                    heap::RtlFreeHeap(teb::process_heap(), 0, e.old as *mut u8);
                }
            }
        }
        return if s < 0 { Err(s) } else { Ok(()) };
    }
}

/// Makes one pointer-sized slot writable when it is not already.
fn unprotect_slot(at: usize, needed: bool) -> Option<(usize, usize, u32)> {
    if needed { unprotect(at & !0xFFF, (at & 0xFFF) + 8) } else { None }
}

enum Target<'a> {
    Name(&'a [u8]),
    Ordinal(u32),
}

/// The address of an export of `m`, following forwarders. A forwarder's
/// target becomes a dependency of `owner`: the importing module when
/// imports are linked (so that, as on Windows, it is initialised after the
/// forwarding DLL), the module asked when GetProcAddress follows one.
fn resolve(owner: *mut Module, m: *mut Module, t: Target<'_>, hint: u32) -> Result<usize, i32> {
    let (mut name, mut ordinal): (Vec<u8>, Option<u32>) = match t {
        Target::Name(n) => (n.to_vec(), None),
        Target::Ordinal(o) => (Vec::new(), Some(o)),
    };
    let mut hint = hint;
    let mut module = m;
    for _ in 0..16 {
        // SAFETY: a live module.
        let (base, size) = unsafe { ((*module).base, (*module).size) };
        let h = headers_at(base)?;
        let img = Mapped { base, size };
        let bad = |_| STATUS_INVALID_IMAGE_FORMAT;
        let found = match (pe::exports(&img, h.dir(pe::DIR_EXPORT)).map_err(bad)?, ordinal) {
            (Some(e), None) => e.by_name(&img, &name, hint).map_err(bad)?,
            (Some(e), Some(o)) => e.by_ordinal(&img, o).map_err(bad)?,
            (None, _) => None,
        };
        match found {
            Some(Export::Rva(r)) => return Ok(base + r as usize),
            Some(Export::Forward { rva, .. }) => {
                let f = &pe::read_name(&img, rva).map_err(bad)?[..];
                let dot = f.iter().rposition(|&c| c == b'.').ok_or(STATUS_INVALID_IMAGE_FORMAT)?;
                let dll: Vec<u16> = f[..dot].iter().map(|&b| u16::from(b)).collect();
                let next = load(&dll, &Search::Default)?;
                // The target stays loaded as long as `owner`; it is
                // initialised by the caller's next `initialize` pass.
                add_dep(owner, next);
                match f[dot + 1..].strip_prefix(b"#") {
                    Some(n) => {
                        ordinal = Some(core::str::from_utf8(n).ok().and_then(|s| s.parse().ok()).ok_or(STATUS_INVALID_IMAGE_FORMAT)?);
                        name.clear();
                    }
                    None => {
                        name = f[dot + 1..].to_vec();
                        ordinal = None;
                    }
                }
                hint = 0;
                module = next;
            }
            None => {
                return Err(match ordinal {
                    None => {
                        opos_dllrt::log(format_args!("loader: {} not found", core::str::from_utf8(&name).unwrap_or("?")));
                        STATUS_ENTRYPOINT_NOT_FOUND
                    }
                    Some(o) => {
                        opos_dllrt::log(format_args!("loader: ordinal {o} not found"));
                        STATUS_ORDINAL_NOT_FOUND
                    }
                });
            }
        }
    }
    Err(STATUS_INVALID_IMAGE_FORMAT)
}

type DllMain = unsafe extern "system" fn(usize, u32, usize) -> i32;
type TlsCallback = unsafe extern "system" fn(usize, u32, usize);

/// Calls `m`'s TLS callbacks with `reason`.
fn tls_callbacks(m: *mut Module, reason: u32) {
    // SAFETY: a live module.
    let (base, tls) = unsafe { ((*m).base, (*m).tls) };
    let Some(tls) = tls else { return };
    let mut at = tls.callbacks;
    if at == 0 {
        return;
    }
    loop {
        // SAFETY: a NULL-terminated array of function pointers in the image.
        let f = unsafe { (at as *const usize).read() };
        if f == 0 {
            break;
        }
        // SAFETY: a callback of the image, called as Windows does.
        unsafe { core::mem::transmute::<usize, TlsCallback>(f)(base, reason, 0) };
        at += 8;
    }
}

/// Runs `m`'s DllMain; false if it refused (process attach only).
fn dll_main(m: *mut Module, reason: u32, reserved: usize) -> bool {
    // SAFETY: a live module.
    let (base, entry, dll) = unsafe { ((*m).base, (*m).entry, (*m).dll) };
    if !dll || entry == 0 {
        return true;
    }
    // SAFETY: the DLL's entry point.
    unsafe { core::mem::transmute::<usize, DllMain>(entry)(base, reason, reserved) != 0 }
}

/// Initialises `m` and everything it depends on that is not initialised
/// yet, dependencies first. Each call is a new pass over the graph, so a
/// module reached only through an initialised one (the target of a
/// forwarder resolved later) is found too.
fn initialize(m: *mut Module, process_start: bool) -> Result<(), i32> {
    let st = state();
    st.init_pass = st.init_pass.wrapping_add(1).max(1);
    let pass = st.init_pass;
    init_walk(m, pass, process_start)
}

fn init_walk(m: *mut Module, pass: u32, process_start: bool) -> Result<(), i32> {
    // SAFETY: a live module.
    unsafe {
        if (*m).visit == pass {
            return Ok(());
        }
        (*m).visit = pass;
    }
    // SAFETY: as above.
    let deps = unsafe { (*m).deps.clone() };
    for d in deps {
        init_walk(d, pass, process_start)?;
    }
    // SAFETY: as above.
    if unsafe { (*m).initialized || (*m).no_resolve } {
        return Ok(());
    }
    // SAFETY: as above.
    unsafe { (*m).initialized = true };
    let st = state();
    // SAFETY: a live module and the loader data.
    unsafe {
        ListEntry::push_back(&raw mut (*st.ldr).init_order, &raw mut (*m).init_links);
        (*m).flags |= LDRP_ENTRY_PROCESSED;
    }
    st.init_order.push(m);
    tls_callbacks(m, DLL_PROCESS_ATTACH);
    // A DLL that refuses still gets DLL_PROCESS_DETACH when it is
    // unloaded, as on Windows.
    // SAFETY: as above.
    unsafe { (*m).attached = true };
    if !dll_main(m, DLL_PROCESS_ATTACH, usize::from(process_start)) {
        // SAFETY: a live module's path.
        let name: alloc::string::String = char::decode_utf16(unsafe { (*m).base_name.units() }.iter().copied()).map(|c| c.unwrap_or('?')).collect();
        opos_dllrt::log(format_args!("loader: {name} failed to initialise"));
        return Err(STATUS_DLL_INIT_FAILED);
    }
    // SAFETY: as above.
    unsafe { (*m).flags |= LDRP_PROCESS_ATTACH_CALLED };
    Ok(())
}

/// Gives the current thread (which has none yet) a TLS vector with a
/// block for every module with static TLS. The vector exists even when
/// empty: a DLL with TLS loaded later is added to every thread's vector.
fn make_thread_tls() {
    let st = state();
    let n = st.tls_modules.len();
    let vec = new_vector(n);
    if vec.is_null() {
        return;
    }
    for (i, &m) in st.tls_modules.iter().enumerate() {
        if m.is_null() || m == RETIRED {
            continue;
        }
        // SAFETY: a live module with TLS.
        let Some(t) = (unsafe { (*m).tls }) else { continue };
        // SAFETY: `vec` has `n` slots.
        unsafe { vec.add(i).write(new_block(&t) as usize) };
    }
    // SAFETY: the TEB field.
    unsafe { teb::set(teb::teb(), T::THREAD_LOCAL_STORAGE_POINTER, vec) };
}

/// Frees the current thread's TLS blocks.
fn free_thread_tls() {
    // SAFETY: the TEB field.
    let v: *mut usize = unsafe { teb::get(teb::teb(), T::THREAD_LOCAL_STORAGE_POINTER) };
    if v.is_null() {
        return;
    }
    // SAFETY: vectors we made carry their length in front.
    let n = unsafe { v.sub(1).read() };
    for i in 0..n {
        // SAFETY: the vector has `n` slots.
        let b = unsafe { v.add(i).read() };
        heap::RtlFreeHeap(teb::process_heap(), 0, b as *mut u8);
    }
    free_vector(v);
    // SAFETY: the TEB field.
    unsafe { teb::set(teb::teb(), T::THREAD_LOCAL_STORAGE_POINTER, ptr::null_mut::<usize>()) };
    free_retired_vectors();
}

/// Initialises the process: heap, loader data, the program's imports,
/// static TLS and DLL initialisation. Runs on the first thread.
pub fn init_process() -> Result<(), i32> {
    if !heap::init_process_heap() {
        return Err(STATUS_NO_MEMORY);
    }
    LOADER_LOCK.enter();
    let r = init_process_locked();
    LOADER_LOCK.leave();
    r
}

fn init_process_locked() -> Result<(), i32> {
    let ldr = Box::into_raw(Box::new(LdrData {
        length: size_of::<LdrData>() as u32,
        initialized: 1,
        ss_handle: 0,
        load_order: ListEntry::empty(),
        memory_order: ListEntry::empty(),
        init_order: ListEntry::empty(),
        entry_in_progress: 0,
        shutdown_in_progress: 0,
        shutdown_thread: 0,
    }));
    // SAFETY: fresh loader data; the PEB field.
    unsafe {
        ListEntry::init_head(&raw mut (*ldr).load_order);
        ListEntry::init_head(&raw mut (*ldr).memory_order);
        ListEntry::init_head(&raw mut (*ldr).init_order);
        teb::set(teb::peb(), P::LDR, ldr);
        teb::set(teb::peb(), P::LOADER_LOCK, &raw const LOADER_LOCK as usize);
    }
    state().ldr = ldr;
    // The program first, then ntdll itself.
    // SAFETY: PEB fields set by the kernel.
    let exe_base: usize = unsafe { teb::get(teb::peb(), P::IMAGE_BASE_ADDRESS) };
    let image: UnicodeString = unsafe { teb::get(teb::process_parameters(), PP::IMAGE_PATH_NAME) };
    let exe = new_module(exe_base, unsafe { image.units() }.to_vec(), true)?;
    state().exe = exe;
    let mut ntdll_path = utf16(SYSTEM_DIR);
    ntdll_path.extend(utf16("ntdll.dll"));
    // SAFETY: the linker's symbol for our own image base.
    let ntdll = new_module(unsafe { &__ImageBase } as *const u8 as usize, ntdll_path, true)?;
    // ntdll needs no initialisation of its own.
    // SAFETY: a live module.
    unsafe { (*ntdll).initialized = true };
    bind(exe, &Search::Default)?;
    make_thread_tls();
    VECTORS.store(true, Ordering::Release);
    THREADS.fetch_add(1, Ordering::AcqRel);
    initialize(exe, true)?;
    INITIALIZED.store(true, Ordering::Release);
    Ok(())
}

/// Thread start-up: TLS blocks, then DLL_THREAD_ATTACH everywhere.
pub fn init_thread() {
    LOADER_LOCK.enter();
    THREADS.fetch_add(1, Ordering::AcqRel);
    make_thread_tls();
    for &m in &state().init_order.clone() {
        tls_callbacks(m, DLL_THREAD_ATTACH);
        // SAFETY: a live module.
        if unsafe { (*m).thread_calls } {
            dll_main(m, DLL_THREAD_ATTACH, 0);
        }
    }
    LOADER_LOCK.leave();
}

#[unsafe(no_mangle)]
pub extern "system" fn LdrShutdownThread() {
    LOADER_LOCK.enter();
    let st = state();
    if !st.shutting_down {
        for &m in st.init_order.clone().iter().rev() {
            tls_callbacks(m, DLL_THREAD_DETACH);
            // SAFETY: a live module.
            if unsafe { (*m).thread_calls } {
                dll_main(m, DLL_THREAD_DETACH, 0);
            }
        }
        free_thread_tls();
    }
    LOADER_LOCK.leave();
}

/// ExitProcess, as Windows does it: with the loader lock held (so no other
/// thread is inside the loader), every other thread is ended and has
/// exited; then the DLLs are detached; then the process ends.
#[unsafe(no_mangle)]
pub extern "system" fn RtlExitUserProcess(status: u32) -> ! {
    LOADER_LOCK.enter();
    // The other threads end wherever they are. None may be inside the
    // process heap, whose lock would stay taken: the DLLs still need it.
    let heap = teb::process_heap();
    heap::RtlLockHeap(heap);
    // SAFETY: NULL = every thread of this process but the caller.
    unsafe { NtTerminateProcess(0, status as usize) };
    // SAFETY: no other thread is left.
    unsafe { crate::sync::other_threads_ended(status) };
    heap::RtlUnlockHeap(heap);
    LdrShutdownProcess();
    loop {
        // SAFETY: ending our own process.
        unsafe { NtTerminateProcess(CURRENT_PROCESS, status as usize) };
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn LdrShutdownProcess() {
    LOADER_LOCK.enter();
    let st = state();
    if !st.shutting_down {
        st.shutting_down = true;
        // SAFETY: the loader data.
        unsafe {
            (*st.ldr).shutdown_in_progress = 1;
            (*st.ldr).shutdown_thread = teb::thread_id();
        }
        for &m in st.init_order.clone().iter().rev() {
            tls_callbacks(m, DLL_PROCESS_DETACH);
            dll_main(m, DLL_PROCESS_DETACH, 1);
        }
    }
    LOADER_LOCK.leave();
}

// ---------------------------------------------------------- the API ----

fn module_of(handle: usize) -> Option<*mut Module> {
    state().modules.iter().copied().find(|&m| unsafe { (*m).base } == handle)
}

/// OpOS's own (for kernel32's LoadLibraryEx data-file loads): the full
/// path of the file the loader would map for `name` with DllPath `path`,
/// NUL-terminated into `out` (`out_len` units). STATUS_DLL_NOT_FOUND if
/// there is no such file, STATUS_BUFFER_TOO_SMALL if it does not fit.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpLdrFindDllFile(path: *const u16, name: *const UnicodeString, out: *mut u16, out_len: u32) -> i32 {
    if name.is_null() || out.is_null() {
        return STATUS_INVALID_PARAMETER;
    }
    // SAFETY: the caller's strings.
    let (search, n) = unsafe { (Search::from_dll_path(path), (*name).units().to_vec()) };
    LOADER_LOCK.enter();
    let found = find_file(&n, &search);
    LOADER_LOCK.leave();
    let Some(p) = found else { return STATUS_DLL_NOT_FOUND };
    if p.len() >= out_len as usize {
        return STATUS_BUFFER_TOO_SMALL;
    }
    // SAFETY: the caller's buffer of `out_len` units.
    unsafe {
        ptr::copy_nonoverlapping(p.as_ptr(), out, p.len());
        out.add(p.len()).write(0);
    }
    0
}

/// LdrLoadDll(DllPath, DllCharacteristics, name, out handle). DllPath:
/// NULL (the default search) or directories separated by `;` (see
/// `Search::from_dll_path`). *DllCharacteristics with
/// IMAGE_FILE_EXECUTABLE_IMAGE (2): DONT_RESOLVE_DLL_REFERENCES.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LdrLoadDll(path: *const u16, characteristics: *const u32, name: *const UnicodeString, handle: *mut usize) -> i32 {
    if name.is_null() || handle.is_null() {
        return STATUS_INVALID_PARAMETER;
    }
    // SAFETY: the caller's value.
    let resolve = characteristics.is_null() || unsafe { characteristics.read() } & 2 == 0;
    // SAFETY: the caller's string.
    let search = unsafe { Search::from_dll_path(path) };
    // SAFETY: the caller's UNICODE_STRING.
    let n = unsafe { (*name).units() }.to_vec();
    LOADER_LOCK.enter();
    let r = load_with(&n, &search, resolve).and_then(|m| match initialize(m, false) {
        Ok(()) => Ok(m),
        Err(e) => {
            // Undone: whatever this call loaded is unloaded again.
            release(m);
            Err(e)
        }
    });
    LOADER_LOCK.leave();
    match r {
        Ok(m) => {
            // SAFETY: the caller's out pointer; a live module.
            unsafe { handle.write((*m).base) };
            0
        }
        Err(e) => e,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LdrGetDllHandle(_path: *const u16, _characteristics: *const u32, name: *const UnicodeString, handle: *mut usize) -> i32 {
    // GetModuleHandle adds no reference (LDR_GET_DLL_HANDLE_EX_UNCHANGED_REFCOUNT).
    // SAFETY: forwarded.
    unsafe { LdrGetDllHandleEx(1, _path, _characteristics, name, handle) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LdrGetDllHandleEx(flags: u32, _path: *const u16, _characteristics: *const u32, name: *const UnicodeString, handle: *mut usize) -> i32 {
    if name.is_null() || handle.is_null() {
        return STATUS_INVALID_PARAMETER;
    }
    // SAFETY: the caller's string.
    let n = unsafe { (*name).units() };
    // A name with a separator stands for that file, matched by full path;
    // a plain name is matched by the modules' names.
    let path = n.iter().any(|&c| c == BS || c == SLASH);
    let canon = if path { Vec::new() } else { canonical(n) };
    LOADER_LOCK.enter();
    let found = if path { find_loaded_by_path(n) } else { find_loaded(&canon) };
    if let Some(m) = found {
        // LDR_GET_DLL_HANDLE_EX_UNCHANGED_REFCOUNT = 1, _PIN = 2.
        if flags & 1 == 0 {
            // SAFETY: a live module.
            unsafe { (*m).refs = if flags & 2 != 0 { u32::MAX } else { (*m).refs.saturating_add(1) } };
        }
    }
    LOADER_LOCK.leave();
    match found {
        Some(m) => {
            // SAFETY: the caller's out pointer; a live module.
            unsafe { handle.write((*m).base) };
            0
        }
        None => {
            // SAFETY: the caller's out pointer.
            unsafe { handle.write(0) };
            STATUS_DLL_NOT_FOUND
        }
    }
}

/// ANSI_STRING.
#[repr(C)]
pub struct AnsiString {
    pub length: u16,
    pub maximum: u16,
    pub buffer: *const u8,
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LdrGetProcedureAddress(module: usize, name: *const AnsiString, ordinal: u32, address: *mut usize) -> i32 {
    if address.is_null() {
        return STATUS_INVALID_PARAMETER;
    }
    LOADER_LOCK.enter();
    let r = match module_of(module) {
        None => Err(STATUS_DLL_NOT_FOUND),
        Some(m) => {
            let r = if name.is_null() {
                resolve(m, m, Target::Ordinal(ordinal), 0)
            } else {
                // SAFETY: the caller's ANSI_STRING.
                let n = unsafe { core::slice::from_raw_parts((*name).buffer, usize::from((*name).length)) };
                resolve(m, m, Target::Name(n), 0)
            };
            // A forwarder may have loaded its target: it is initialised
            // before its function is handed out.
            r.and_then(|a| initialize(m, false).map(|()| a))
        }
    };
    LOADER_LOCK.leave();
    match r {
        Ok(a) => {
            // SAFETY: the caller's out pointer.
            unsafe { address.write(a) };
            0
        }
        Err(e) => e,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn LdrUnloadDll(module: usize) -> i32 {
    LOADER_LOCK.enter();
    let r = match module_of(module) {
        None => STATUS_DLL_NOT_FOUND,
        Some(m) => {
            // Unloaded with its last reference (the modules that import it
            // hold references of their own).
            release(m);
            0
        }
    };
    LOADER_LOCK.leave();
    r
}

#[unsafe(no_mangle)]
pub extern "system" fn LdrAddRefDll(flags: u32, module: usize) -> i32 {
    LOADER_LOCK.enter();
    let r = match module_of(module) {
        None => STATUS_DLL_NOT_FOUND,
        Some(m) => {
            // SAFETY: a live module. LDR_ADDREF_DLL_PIN = 1.
            unsafe { (*m).refs = if flags & 1 != 0 { u32::MAX } else { (*m).refs.saturating_add(1) } };
            0
        }
    };
    LOADER_LOCK.leave();
    r
}

#[unsafe(no_mangle)]
pub extern "system" fn LdrDisableThreadCalloutsForDll(module: usize) -> i32 {
    LOADER_LOCK.enter();
    let r = match module_of(module) {
        None => STATUS_DLL_NOT_FOUND,
        Some(m) => {
            // SAFETY: a live module.
            unsafe { (*m).thread_calls = false };
            0
        }
    };
    LOADER_LOCK.leave();
    r
}

/// The module containing `addr`.
pub fn find_by_address(addr: usize) -> Option<*mut Module> {
    LOADER_LOCK.enter();
    let r = state().modules.iter().copied().find(|&m| {
        // SAFETY: live modules.
        let (b, s) = unsafe { ((*m).base, (*m).size as usize) };
        addr >= b && addr < b + s
    });
    LOADER_LOCK.leave();
    r
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LdrFindEntryForAddress(addr: usize, entry: *mut *mut Module) -> i32 {
    match find_by_address(addr) {
        Some(m) => {
            // SAFETY: the caller's out pointer.
            unsafe { entry.write(m) };
            0
        }
        None => 0xC000_0135u32 as i32,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlPcToFileHeader(pc: usize, base: *mut usize) -> usize {
    let b = find_by_address(pc).map_or(0, |m| unsafe { (*m).base });
    if !base.is_null() {
        // SAFETY: the caller's out pointer.
        unsafe { base.write(b) };
    }
    b
}

#[unsafe(no_mangle)]
pub extern "system" fn RtlImageNtHeader(base: usize) -> usize {
    if base == 0 {
        return 0;
    }
    // SAFETY: the caller passes a mapped image.
    let pe = unsafe { ((base + 0x3C) as *const u32).read_unaligned() } as usize;
    if headers_at(base).is_ok() { base + pe } else { 0 }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LdrLockLoaderLock(_flags: u32, disposition: *mut u32, cookie: *mut usize) -> i32 {
    LOADER_LOCK.enter();
    if !disposition.is_null() {
        // SAFETY: the caller's out pointer (1 = acquired).
        unsafe { disposition.write(1) };
    }
    if !cookie.is_null() {
        // SAFETY: as above.
        unsafe { cookie.write(1) };
    }
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn LdrUnlockLoaderLock(_flags: u32, _cookie: usize) -> i32 {
    LOADER_LOCK.leave();
    0
}

/// The full path of module `handle` (0 = the program).
pub fn module_path(handle: usize) -> Option<Vec<u16>> {
    LOADER_LOCK.enter();
    let st = state();
    let m = if handle == 0 { Some(st.exe) } else { module_of(handle) };
    // SAFETY: a live module.
    let r = m.map(|m| unsafe { (*m).full_name.units() }.to_vec());
    LOADER_LOCK.leave();
    r
}

// ------------------------------------------------------------ image table ----

/// One image's exception table, for the exception dispatcher.
struct ImageSlot {
    /// 0 = free. Written last when an image is published.
    base: AtomicUsize,
    size: AtomicUsize,
    table: AtomicUsize,
    count: AtomicUsize,
}

const IMAGE_SLOTS: usize = 512;
#[allow(clippy::declare_interior_mutable_const)]
const EMPTY_SLOT: ImageSlot = ImageSlot { base: AtomicUsize::new(0), size: AtomicUsize::new(0), table: AtomicUsize::new(0), count: AtomicUsize::new(0) };
static IMAGES: [ImageSlot; IMAGE_SLOTS] = [EMPTY_SLOT; IMAGE_SLOTS];
static IMAGE_COUNT: AtomicUsize = AtomicUsize::new(0);

/// Records a mapped image's RUNTIME_FUNCTION table. Exception dispatch
/// reads the table without taking the loader lock (it may run while any
/// thread holds it): a slot's other fields are written before its base,
/// and an unloaded image's slot is freed (base 0) before it is used
/// again. Callers hold the loader lock.
fn publish_image(base: usize, size: u32, rva: u32, bytes: u32) {
    let n = IMAGE_COUNT.load(Ordering::Relaxed);
    let i = IMAGES[..n].iter().position(|s| s.base.load(Ordering::Relaxed) == 0).unwrap_or(n);
    if i >= IMAGE_SLOTS {
        return;
    }
    let s = &IMAGES[i];
    s.size.store(size as usize, Ordering::Relaxed);
    s.table.store(base + rva as usize, Ordering::Relaxed);
    s.count.store(if rva == 0 { 0 } else { (bytes / 12) as usize }, Ordering::Relaxed);
    s.base.store(base, Ordering::Release);
    if i == n {
        IMAGE_COUNT.store(i + 1, Ordering::Release);
    }
}

/// Forgets an image that is being unmapped. Callers hold the loader lock.
fn unpublish_image(base: usize) {
    let n = IMAGE_COUNT.load(Ordering::Relaxed);
    if let Some(s) = IMAGES[..n].iter().find(|s| s.base.load(Ordering::Relaxed) == base) {
        s.base.store(0, Ordering::Release);
    }
}

/// The image containing `pc`, as the unwinder sees it (no lock taken).
pub fn image_of(pc: u64) -> Option<opos_rtl::unwind::Image> {
    let n = IMAGE_COUNT.load(Ordering::Acquire);
    IMAGES[..n].iter().find_map(|s| {
        let base = s.base.load(Ordering::Acquire) as u64;
        let size = s.size.load(Ordering::Relaxed) as u64;
        (base != 0 && pc >= base && pc < base + size).then(|| opos_rtl::unwind::Image {
            base,
            size: size as u32,
            table: s.table.load(Ordering::Relaxed) as u64,
            count: s.count.load(Ordering::Relaxed) as u32,
        })
    })
}
