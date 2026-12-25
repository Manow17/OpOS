//! Toolhelp snapshots: lists of the processes, the threads, or a process's
//! modules. A snapshot is a section, so CloseHandle ends it and a child can
//! inherit it; it holds the W entries as they are given, and for each list
//! which one comes next.
//!
//! Measured on Windows 11 (k32snap.c): the first process is number 0,
//! "[System Process]"; dwSize must be exactly the structure's
//! (ERROR_BAD_LENGTH); a list that has ended, or was not asked for, is
//! ERROR_NO_MORE_FILES; asking for the next one first starts at the first.

use crate::error::{ERROR_INVALID_HANDLE, SetLastError, fail};
use crate::modules::Module;
use crate::nt::{self, ObjectAttributes};
use crate::procinfo::{SYSTEM_PROCESS_INFORMATION, system_buffer};
use crate::remote::CURRENT_PROCESS;
use alloc::vec::Vec;

const SNAP_PROCESS: u32 = 0x2;
const SNAP_THREAD: u32 = 0x4;
const SNAP_MODULE: u32 = 0x8;
const SNAP_INHERIT: u32 = 0x8000_0000;

const INVALID_HANDLE_VALUE: usize = usize::MAX;
const ERROR_NO_MORE_FILES: u32 = 18;
const ERROR_BAD_LENGTH: u32 = 24;

const PROCESS_VM_READ: u32 = 0x10;
const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;

const MAX_PATH: usize = 260;
/// MAX_MODULE_NAME32 and the NUL.
const MAX_MODULE_NAME: usize = 256;

/// PROCESSENTRY32W; the A one has the same fields before its name.
#[repr(C)]
#[derive(Clone, Copy)]
struct ProcessEntry {
    size: u32,
    usage: u32,
    id: u32,
    heap: usize,
    module: u32,
    threads: u32,
    parent: u32,
    base_priority: i32,
    flags: u32,
    name: [u16; MAX_PATH],
}

/// PROCESSENTRY32.
#[repr(C)]
#[derive(Clone, Copy)]
struct ProcessEntryA {
    size: u32,
    usage: u32,
    id: u32,
    heap: usize,
    module: u32,
    threads: u32,
    parent: u32,
    base_priority: i32,
    flags: u32,
    name: [u8; MAX_PATH],
}

/// THREADENTRY32.
#[repr(C)]
#[derive(Clone, Copy)]
struct ThreadEntry {
    size: u32,
    usage: u32,
    id: u32,
    owner: u32,
    base_priority: i32,
    delta_priority: i32,
    flags: u32,
}

/// MODULEENTRY32W; the A one has the same fields before its names.
#[repr(C)]
#[derive(Clone, Copy)]
struct ModuleEntry {
    size: u32,
    id: u32,
    process: u32,
    usage: u32,
    process_usage: u32,
    base: usize,
    base_size: u32,
    handle: usize,
    name: [u16; MAX_MODULE_NAME],
    path: [u16; MAX_PATH],
}

/// MODULEENTRY32.
#[repr(C)]
#[derive(Clone, Copy)]
struct ModuleEntryA {
    size: u32,
    id: u32,
    process: u32,
    usage: u32,
    process_usage: u32,
    base: usize,
    base_size: u32,
    handle: usize,
    name: [u8; MAX_MODULE_NAME],
    path: [u8; MAX_PATH],
}

/// `text`, cut to fit, and NULs.
fn fixed<T: Copy + Default, const N: usize>(text: &[T]) -> [T; N] {
    let mut out = [T::default(); N];
    let n = text.len().min(N - 1);
    out[..n].copy_from_slice(&text[..n]);
    out
}

/// A name of an entry in the ANSI code page.
fn ansi<const N: usize>(text: &[u16]) -> [u8; N] {
    let n = text.iter().position(|&c| c == 0).unwrap_or(text.len());
    fixed(&crate::nls::to_ansi(&text[..n]))
}

impl From<ProcessEntry> for ProcessEntryA {
    fn from(e: ProcessEntry) -> Self {
        ProcessEntryA {
            size: size_of::<Self>() as u32,
            usage: e.usage,
            id: e.id,
            heap: e.heap,
            module: e.module,
            threads: e.threads,
            parent: e.parent,
            base_priority: e.base_priority,
            flags: e.flags,
            name: ansi(&e.name),
        }
    }
}

impl From<ModuleEntry> for ModuleEntryA {
    fn from(e: ModuleEntry) -> Self {
        ModuleEntryA {
            size: size_of::<Self>() as u32,
            id: e.id,
            process: e.process,
            usage: e.usage,
            process_usage: e.process_usage,
            base: e.base,
            base_size: e.base_size,
            handle: e.handle,
            name: ansi(&e.name),
            path: ansi(&e.path),
        }
    }
}

// ---------------------------------------------------------- making one ----

/// The lists of a snapshot, in the order of its header.
#[derive(Default)]
struct Lists {
    processes: Vec<ProcessEntry>,
    threads: Vec<ThreadEntry>,
    modules: Vec<ModuleEntry>,
}

/// SYSTEM_PROCESS_INFORMATION as far as it is used here.
#[repr(C)]
#[derive(Clone, Copy)]
struct SystemProcess {
    next: u32,
    threads: u32,
    times: [u64; 6],
    name: nt::UnicodeString,
    base_priority: i32,
    id: usize,
    parent: usize,
}

/// SYSTEM_THREAD_INFORMATION: 80 bytes, in an array after the 256 of its
/// process.
#[repr(C)]
#[derive(Clone, Copy)]
struct SystemThread {
    times: [u64; 4],
    start: usize,
    process: usize,
    id: usize,
    priority: i32,
    base_priority: i32,
    rest: [u32; 4],
}

const THREADS_AT: usize = 0x100;

/// The processes, and the threads of all.
fn list_processes(lists: &mut Lists) -> Option<()> {
    let (list, used) = system_buffer(SYSTEM_PROCESS_INFORMATION, 64 << 10)?;
    let start = list.as_ptr().cast::<u8>();
    let unnamed: Vec<u16> = "[System Process]".encode_utf16().collect();
    let mut at = 0;
    while at + THREADS_AT <= used {
        // SAFETY: the kernel's list: an entry at `at`, whose name and threads
        // are in the buffer too.
        let (p, name, threads) = unsafe {
            let p = start.add(at).cast::<SystemProcess>().read();
            let name = if p.name.buffer.is_null() { &[][..] } else { core::slice::from_raw_parts(p.name.buffer, usize::from(p.name.length / 2)) };
            (p, name, core::slice::from_raw_parts(start.add(at + THREADS_AT).cast::<SystemThread>(), p.threads as usize))
        };
        lists.processes.push(ProcessEntry {
            size: size_of::<ProcessEntry>() as u32,
            usage: 0,
            id: p.id as u32,
            heap: 0,
            module: 0,
            threads: p.threads,
            parent: p.parent as u32,
            base_priority: p.base_priority,
            flags: 0,
            name: fixed(if p.id == 0 { &unnamed[..] } else { name }),
        });
        lists.threads.extend(threads.iter().map(|t| ThreadEntry {
            size: size_of::<ThreadEntry>() as u32,
            usage: 0,
            id: t.id as u32,
            owner: p.id as u32,
            base_priority: t.base_priority,
            delta_priority: 0,
            flags: 0,
        }));
        if p.next == 0 {
            break;
        }
        at += p.next as usize;
    }
    Some(())
}

/// The modules of process `id`, 0 for the caller's.
fn list_modules(id: u32) -> Option<Vec<ModuleEntry>> {
    let id = if id == 0 { crate::process::GetCurrentProcessId() } else { id };
    let process = crate::procinfo::OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_READ, 0, id);
    if process == 0 {
        return None;
    }
    let found = crate::modules::of_process(process);
    crate::file::CloseHandle(process);
    let entry = |m: &Module| ModuleEntry {
        size: size_of::<ModuleEntry>() as u32,
        id: 1,
        process: id,
        usage: 0xFFFF,
        process_usage: 0xFFFF,
        base: m.base,
        base_size: m.size,
        handle: m.base,
        name: fixed(&m.name),
        path: fixed(&m.path),
    };
    match found {
        Ok(modules) => Some(modules.iter().map(entry).collect()),
        Err(e) => {
            SetLastError(e);
            None
        }
    }
}

/// Flags that ask for nothing OpOS has (heaps, 32-bit modules) give a snapshot
/// without them.
#[unsafe(no_mangle)]
pub extern "system" fn CreateToolhelp32Snapshot(flags: u32, id: u32) -> usize {
    let mut lists = Lists::default();
    if flags & SNAP_MODULE != 0 {
        let Some(modules) = list_modules(id) else { return INVALID_HANDLE_VALUE };
        lists.modules = modules;
    }
    if flags & (SNAP_PROCESS | SNAP_THREAD) != 0 && list_processes(&mut lists).is_none() {
        return INVALID_HANDLE_VALUE;
    }
    store(&lists, flags & SNAP_INHERIT != 0).unwrap_or(INVALID_HANDLE_VALUE)
}

// ------------------------------------------------------- its section ----

/// What a snapshot's section begins with.
#[repr(C)]
#[derive(Clone, Copy)]
struct Header {
    magic: u64,
    lists: [ListHeader; 3],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct ListHeader {
    /// Of the first entry, from the start of the section.
    at: usize,
    count: usize,
    /// The entry given next.
    next: usize,
}

const MAGIC: u64 = u64::from_le_bytes(*b"Toolhelp");

/// An entry, and which list of the header it is in.
trait Entry: Copy {
    const LIST: usize;
}

impl Entry for ProcessEntry {
    const LIST: usize = 0;
}

impl Entry for ThreadEntry {
    const LIST: usize = 1;
}

impl Entry for ModuleEntry {
    const LIST: usize = 2;
}

/// A view of a snapshot's section.
struct View {
    base: usize,
    size: usize,
}

impl View {
    fn new(section: usize) -> Option<View> {
        const VIEW_SHARE: u32 = 1;
        const PAGE_READWRITE: u32 = 4;
        let (mut base, mut size) = (0, 0);
        // SAFETY: valid out pointers; the kernel checks the handle.
        let s = unsafe { nt::NtMapViewOfSection(section, CURRENT_PROCESS, &mut base, 0, 0, core::ptr::null(), &mut size, VIEW_SHARE, 0, PAGE_READWRITE) };
        if s < 0 {
            fail(s);
            return None;
        }
        Some(View { base, size })
    }

    /// The header, if this is a snapshot.
    fn header(&self) -> Option<*mut Header> {
        let h = self.base as *mut Header;
        // SAFETY: a view is at least a page, which holds the header.
        if unsafe { (&raw const (*h).magic).read() } == MAGIC {
            return Some(h);
        }
        SetLastError(ERROR_INVALID_HANDLE);
        None
    }
}

impl Drop for View {
    fn drop(&mut self) {
        // SAFETY: this view's own mapping, which nothing points into any more.
        unsafe { nt::NtUnmapViewOfSection(CURRENT_PROCESS, self.base) };
    }
}

/// Copies `entries` to `at` in the view and says so in the header.
///
/// # Safety
/// The view has room for them at `at`, which is aligned.
unsafe fn put<T: Entry>(base: usize, at: &mut usize, entries: &[T]) {
    // SAFETY: the caller's contract; the header is at the start.
    unsafe {
        let list = &raw mut (*(base as *mut Header)).lists[T::LIST];
        list.write(ListHeader { at: *at, count: entries.len(), next: 0 });
        core::ptr::copy_nonoverlapping(entries.as_ptr(), (base + *at) as *mut T, entries.len());
    }
    *at += size_of_val(entries).next_multiple_of(align_of::<Header>());
}

/// A new section that holds the lists.
fn store(lists: &Lists, inherit: bool) -> Option<usize> {
    const SECTION_ALL_ACCESS: u32 = 0xF_001F;
    const PAGE_READWRITE: u32 = 4;
    const SEC_COMMIT: u32 = 0x800_0000;
    let sizes = [size_of_val(&lists.processes[..]), size_of_val(&lists.threads[..]), size_of_val(&lists.modules[..])];
    let size: usize = size_of::<Header>() + sizes.iter().map(|s| s.next_multiple_of(align_of::<Header>())).sum::<usize>();
    let (attributes, maximum) = (ObjectAttributes::unnamed(inherit), size as i64);
    let mut section = 0;
    // SAFETY: valid pointers.
    let s = unsafe { nt::NtCreateSection(&mut section, SECTION_ALL_ACCESS, &attributes, &maximum, PAGE_READWRITE, SEC_COMMIT, 0) };
    if s < 0 {
        fail(s);
        return None;
    }
    let Some(view) = View::new(section) else {
        crate::file::CloseHandle(section);
        return None;
    };
    let mut at = size_of::<Header>();
    // SAFETY: the section is as large as the header and the lists.
    unsafe {
        put(view.base, &mut at, &lists.processes);
        put(view.base, &mut at, &lists.threads);
        put(view.base, &mut at, &lists.modules);
        (&raw mut (*(view.base as *mut Header)).magic).write(MAGIC);
    }
    Some(section)
}

/// The next entry of its list, or the first again. The section can be in other
/// processes' hands, so what the header says is not trusted.
fn next<T: Entry>(snapshot: usize, first: bool) -> Option<T> {
    let view = View::new(snapshot)?;
    let header = view.header()?;
    // SAFETY: the header's list.
    let list = unsafe { &raw mut (*header).lists[T::LIST] };
    // SAFETY: as above.
    let l = unsafe { list.read_volatile() };
    let i = if first { 0 } else { l.next };
    let at = i.checked_mul(size_of::<T>()).and_then(|n| n.checked_add(l.at));
    let Some(at) = at.filter(|&at| i < l.count && at.checked_add(size_of::<T>()).is_some_and(|end| end <= view.size)) else {
        SetLastError(ERROR_NO_MORE_FILES);
        return None;
    };
    // SAFETY: the header's field, and an entry inside the view, which takes
    // any bytes.
    unsafe {
        (&raw mut (*list).next).write_volatile(i + 1);
        Some(((view.base + at) as *const T).read_unaligned())
    }
}

/// Gives the next or first `T` as an `Out`.
///
/// # Safety
/// `out` starts with its size, and has that many writable bytes.
unsafe fn give<T: Entry, Out: From<T>>(snapshot: usize, out: *mut Out, first: bool) -> i32 {
    // SAFETY: the caller's contract.
    if unsafe { out.cast::<u32>().read_unaligned() } as usize != size_of::<Out>() {
        SetLastError(ERROR_BAD_LENGTH);
        return 0;
    }
    let Some(e) = next::<T>(snapshot, first) else { return 0 };
    // SAFETY: the caller's contract.
    unsafe { out.write_unaligned(Out::from(e)) };
    1
}

macro_rules! walks {
    ($($first:ident, $next:ident: $entry:ty => $out:ty;)*) => {$(
        /// # Safety
        /// As [`give`].
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $first(snapshot: usize, out: *mut u8) -> i32 {
            // SAFETY: forwarded.
            unsafe { give::<$entry, $out>(snapshot, out.cast(), true) }
        }

        /// # Safety
        /// As [`give`].
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $next(snapshot: usize, out: *mut u8) -> i32 {
            // SAFETY: forwarded.
            unsafe { give::<$entry, $out>(snapshot, out.cast(), false) }
        }
    )*};
}

walks! {
    Process32First, Process32Next: ProcessEntry => ProcessEntryA;
    Process32FirstW, Process32NextW: ProcessEntry => ProcessEntry;
    Thread32First, Thread32Next: ThreadEntry => ThreadEntry;
    Module32First, Module32Next: ModuleEntry => ModuleEntryA;
    Module32FirstW, Module32NextW: ModuleEntry => ModuleEntry;
}

/// ReadProcessMemory for a process id, 0 for the caller's.
///
/// # Safety
/// `buffer` has room for `size` bytes; `read` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Toolhelp32ReadProcessMemory(id: u32, base: usize, buffer: *mut u8, size: usize, read: *mut usize) -> i32 {
    let id = if id == 0 { crate::process::GetCurrentProcessId() } else { id };
    let process = crate::procinfo::OpenProcess(PROCESS_VM_READ, 0, id);
    if process == 0 {
        return 0;
    }
    // SAFETY: forwarded.
    let r = unsafe { crate::remote::ReadProcessMemory(process, base, buffer, size, read) };
    crate::file::CloseHandle(process);
    r
}
