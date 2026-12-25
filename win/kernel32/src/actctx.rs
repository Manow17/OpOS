//! Activation contexts: which versions of its assemblies a program wants,
//! from a manifest.
//!
//! OpOS has one version of each DLL and redirects to none, so a context only
//! has to be there: it is made from a manifest that is whole
//! ([`opos_rtl::manifest::is_whole`]), is active on a thread's stack of them,
//! and can be asked about. No lookup in one finds anything.
//!
//! Measured on Windows 11 (k32actx.c): handle 0 is the context that finds
//! nothing. A new thread begins with the context that is active on the one
//! that makes it. Taking off another than the last one raises an exception,
//! also with DEACTIVATE_ACTCTX_FLAG_FORCE_EARLY_DEACTIVATION; if the program
//! goes on, those above it are gone too. A cookie that is none ends it.

use crate::error::{ERROR_INVALID_HANDLE, ERROR_INVALID_PARAMETER, refuse};
use crate::fault::RaiseException;
use crate::file::{CloseHandle, CreateFileW, GetFileSizeEx, INVALID_HANDLE_VALUE, ansi_arg, wide_z};
use crate::io::ReadFile;
use crate::locked::Locked;
use crate::out::ERROR_INSUFFICIENT_BUFFER;
use crate::path::{full_path, is_sep};
use crate::process::{FreeLibrary, GetCurrentThreadId, LoadLibraryExW, module_path};
use crate::resource::{FindResourceW, LoadResource, SizeofResource};
use alloc::vec::Vec;
use opos_rtl::manifest::is_whole;
use opos_winabi::exception::NONCONTINUABLE;

const ERROR_EMPTY_FILE: u32 = 1006;
const ERROR_NOT_SUPPORTED: u32 = 50;
const ERROR_SXS_SECTION_NOT_FOUND: u32 = 14000;
const ERROR_SXS_CANT_GEN_ACTCTX: u32 = 14001;
const ERROR_SXS_KEY_NOT_FOUND: u32 = 14007;

const STATUS_INVALID_PARAMETER: u32 = 0xC000_000D;
const STATUS_SXS_EARLY_DEACTIVATION: u32 = 0xC015_000F;

const ACTCTX_FLAG_RESOURCE_NAME_VALID: u32 = 0x08;
const ACTCTX_FLAG_SOURCE_IS_ASSEMBLYREF: u32 = 0x40;
const ACTCTX_FLAG_HMODULE_VALID: u32 = 0x80;
const ACTCTX_FLAGS: u32 = 0xFF;
/// The size of an ACTCTX up to its resource's name.
const LEAST_SIZE: u32 = 32;

/// ACTCTXW, and ACTCTXA with other strings.
#[repr(C)]
pub struct ActCtx<T> {
    pub size: u32,
    pub flags: u32,
    pub source: *const T,
    pub processor: u16,
    pub language: u16,
    pub folder: *const T,
    pub resource: *const T,
    pub application: *const T,
    pub module: usize,
}

struct Context {
    handle: usize,
    references: u32,
    /// The whole path of the manifest, or of the file it is a resource of.
    path: Vec<u16>,
}

struct Activation {
    thread: u32,
    cookie: usize,
    context: usize,
}

struct State {
    contexts: Vec<Context>,
    /// Each thread's, in the order they were activated.
    active: Vec<Activation>,
    /// For the next handle or cookie.
    last: usize,
}

static STATE: Locked<State> = Locked::new(State { contexts: Vec::new(), active: Vec::new(), last: 0 });

impl State {
    /// A number that was not given yet, and looks like a handle.
    fn number(&mut self) -> usize {
        self.last += 0x10;
        self.last
    }

    /// Counts a user of `handle` more; false if there is no such context.
    fn hold(&mut self, handle: usize) -> bool {
        let found = self.contexts.iter_mut().find(|c| c.handle == handle);
        handle == 0 || found.map(|c| c.references += 1).is_some()
    }

    fn release(&mut self, handle: usize) {
        if let Some(at) = self.contexts.iter().position(|c| c.handle == handle) {
            self.contexts[at].references -= 1;
            if self.contexts[at].references == 0 {
                self.contexts.swap_remove(at);
            }
        }
    }

    /// Makes a context active on a thread; the cookie, or None if there is no
    /// such context.
    fn activate(&mut self, context: usize, thread: u32) -> Option<usize> {
        self.hold(context).then(|| {
            let cookie = self.number();
            self.active.push(Activation { thread, cookie, context });
            cookie
        })
    }

    /// Takes the last one off a thread's stack; false if there is none.
    fn take_off(&mut self, thread: u32) -> bool {
        let Some(at) = self.active.iter().rposition(|a| a.thread == thread) else { return false };
        let gone = self.active.remove(at);
        self.release(gone.context);
        true
    }

    /// The active context of the calling thread.
    fn current(&self) -> usize {
        let thread = GetCurrentThreadId();
        self.active.iter().rfind(|a| a.thread == thread).map_or(0, |a| a.context)
    }
}

/// Lets go of what a thread that ends left active.
pub(crate) fn thread_detach() {
    let thread = GetCurrentThreadId();
    STATE.with(|s| while s.take_off(thread) {});
}

/// The context that is active on the calling thread; 0 for none.
pub(crate) fn current() -> usize {
    STATE.with(|s| s.current())
}

/// Makes `context` active on `thread`, which has not run yet.
pub(crate) fn hand_down(context: usize, thread: u32) {
    STATE.with(|s| s.activate(context, thread));
}

// ------------------------------------------------------------ making ----

/// The bytes of a file, or None with the last error set.
fn contents(path: *const u16) -> Option<Vec<u8>> {
    const GENERIC_READ: u32 = 0x8000_0000;
    const FILE_SHARE_READ: u32 = 1;
    const OPEN_EXISTING: u32 = 3;
    // SAFETY: a NUL-terminated name; no security attributes.
    let file = unsafe { CreateFileW(path, GENERIC_READ, FILE_SHARE_READ, core::ptr::null(), OPEN_EXISTING, 0, 0) };
    if file == INVALID_HANDLE_VALUE {
        return None;
    }
    let (mut size, mut read) = (0i64, 0u32);
    let mut bytes = Vec::new();
    // SAFETY: valid out pointers, and a buffer of the size given.
    let good = unsafe {
        GetFileSizeEx(file, &mut size) != 0 && {
            bytes.resize(u32::try_from(size).unwrap_or(0) as usize, 0u8);
            bytes.is_empty() || ReadFile(file, bytes.as_mut_ptr(), bytes.len() as u32, &mut read, core::ptr::null_mut()) != 0
        }
    };
    CloseHandle(file);
    bytes.truncate(read as usize);
    good.then_some(bytes)
}

/// The manifest that is resource `name` of the file at `path`.
fn resource(path: *const u16, name: *const u16) -> Option<Vec<u8>> {
    const LOAD_LIBRARY_AS_DATAFILE: u32 = 2;
    const RT_MANIFEST: *const u16 = core::ptr::without_provenance(24);
    let module = LoadLibraryExW(path, 0, LOAD_LIBRARY_AS_DATAFILE);
    if module == 0 {
        return None;
    }
    let found = FindResourceW(module, name, RT_MANIFEST);
    let bytes = (found != 0).then(|| {
        let (at, size) = (LoadResource(module, found), SizeofResource(module, found));
        // SAFETY: a resource of that size, in a file that is still loaded.
        unsafe { core::slice::from_raw_parts(at as *const u8, size as usize) }.to_vec()
    });
    let error = crate::error::GetLastError();
    FreeLibrary(module);
    crate::error::SetLastError(error);
    bytes
}

/// Makes a context; `source` and `name` end with a NUL.
fn create(size: u32, flags: u32, source: Option<&[u16]>, name: *const u16, module: usize) -> usize {
    let refused = |error| {
        refuse(error);
        INVALID_HANDLE_VALUE
    };
    let own = flags & ACTCTX_FLAG_HMODULE_VALID != 0;
    if size < LEAST_SIZE || flags & !ACTCTX_FLAGS != 0 {
        return refused(ERROR_INVALID_PARAMETER);
    }
    if flags & ACTCTX_FLAG_SOURCE_IS_ASSEMBLYREF != 0 {
        return refused(ERROR_SXS_CANT_GEN_ACTCTX);
    }
    let Some(source) = source.or_else(|| own.then(|| module_path(module)).flatten()) else { return refused(ERROR_INVALID_PARAMETER) };
    let Ok(mut path) = full_path(source.strip_suffix(&[0]).unwrap_or(source)) else { return refused(ERROR_INVALID_PARAMETER) };
    path.push(0);
    let named = flags & ACTCTX_FLAG_RESOURCE_NAME_VALID != 0;
    let manifest = if named { resource(path.as_ptr(), name) } else { contents(path.as_ptr()) };
    let Some(manifest) = manifest else { return INVALID_HANDLE_VALUE };
    if manifest.is_empty() {
        return refused(ERROR_EMPTY_FILE);
    }
    if !is_whole(&manifest) {
        return refused(ERROR_SXS_CANT_GEN_ACTCTX);
    }
    path.pop();
    STATE.with(|s| {
        let handle = s.number();
        s.contexts.push(Context { handle, references: 1, path });
        handle
    })
}

/// # Safety
/// `wanted` is null or an ACTCTXW with its size set.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateActCtxW(wanted: *const ActCtx<u16>) -> usize {
    // SAFETY: the caller's contract.
    let Some(w) = (unsafe { wanted.as_ref() }) else {
        refuse(ERROR_INVALID_PARAMETER);
        return INVALID_HANDLE_VALUE;
    };
    // SAFETY: the fields that the flags name are there.
    let (name, module) = unsafe { late_fields(w) };
    create(w.size, w.flags, (!w.source.is_null()).then(|| wide_z(w.source)), name, module)
}

/// # Safety
/// `wanted` is null or an ACTCTXA with its size set.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateActCtxA(wanted: *const ActCtx<u8>) -> usize {
    // SAFETY: the caller's contract.
    let Some(w) = (unsafe { wanted.as_ref() }) else {
        refuse(ERROR_INVALID_PARAMETER);
        return INVALID_HANDLE_VALUE;
    };
    // SAFETY: as above.
    let (name, module) = unsafe { late_fields(w) };
    let source = (!w.source.is_null()).then(|| ansi_arg(w.source));
    // A number is no string.
    let text = (name as usize >> 16 != 0).then(|| ansi_arg(name));
    let name = text.as_ref().map_or(name.cast(), |t| t.as_ptr());
    create(w.size, w.flags, source.as_deref(), name, module)
}

/// The resource's name and the module, which are there if the flags say so.
///
/// # Safety
/// `w` is as large as its flags need.
unsafe fn late_fields<T>(w: *const ActCtx<T>) -> (*const T, usize) {
    // SAFETY: the caller's contract.
    unsafe {
        let named = (*w).flags & ACTCTX_FLAG_RESOURCE_NAME_VALID != 0;
        let own = (*w).flags & ACTCTX_FLAG_HMODULE_VALID != 0;
        (if named { (*w).resource } else { core::ptr::null() }, if own { (*w).module } else { 0 })
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn AddRefActCtx(context: usize) {
    STATE.with(|s| s.hold(context));
}

#[unsafe(no_mangle)]
pub extern "system" fn ReleaseActCtx(context: usize) {
    STATE.with(|s| s.release(context));
}

// -------------------------------------------------------- activating ----

/// # Safety
/// `cookie` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ActivateActCtx(context: usize, cookie: *mut usize) -> i32 {
    if cookie.is_null() {
        return refuse(ERROR_INVALID_PARAMETER);
    }
    let given = STATE.with(|s| s.activate(context, GetCurrentThreadId()));
    let Some(given) = given else { return refuse(ERROR_INVALID_HANDLE) };
    // SAFETY: the caller's contract.
    unsafe { cookie.write_unaligned(given) };
    1
}

#[unsafe(no_mangle)]
pub extern "system" fn DeactivateActCtx(_flags: u32, cookie: usize) -> i32 {
    if cookie == 0 {
        return 1;
    }
    let thread = GetCurrentThreadId();
    // How many of the thread's are above the one meant.
    let above = STATE.with(|s| s.active.iter().rev().filter(|a| a.thread == thread).position(|a| a.cookie == cookie));
    let wrong = match above {
        Some(0) => None,
        Some(_) => Some((STATUS_SXS_EARLY_DEACTIVATION, 0)),
        None => Some((STATUS_INVALID_PARAMETER, NONCONTINUABLE)),
    };
    if let Some((code, flags)) = wrong {
        // SAFETY: an exception without arguments.
        unsafe { RaiseException(code, flags, 0, core::ptr::null()) };
    }
    STATE.with(|s| {
        for _ in 0..above.map_or(0, |n| n + 1) {
            s.take_off(thread);
        }
    });
    1
}

/// # Safety
/// `context` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetCurrentActCtx(context: *mut usize) -> i32 {
    if context.is_null() {
        return refuse(ERROR_INVALID_PARAMETER);
    }
    let current = STATE.with(|s| {
        let current = s.current();
        s.hold(current);
        current
    });
    // SAFETY: the caller's contract.
    unsafe { context.write_unaligned(current) };
    1
}

// ------------------------------------------------------------ asking ----

/// What a lookup of any key gives in section `section`.
fn look_up(section: u32, data: usize) -> i32 {
    /// ACTIVATION_CONTEXT_SECTION_ASSEMBLY_INFORMATION and the last one,
    /// ..._COMPATIBILITY_INFO.
    const SECTIONS: core::ops::RangeInclusive<u32> = 1..=11;
    refuse(match section {
        _ if data == 0 => ERROR_INVALID_PARAMETER,
        s if SECTIONS.contains(&s) => ERROR_SXS_KEY_NOT_FOUND,
        _ => ERROR_SXS_SECTION_NOT_FOUND,
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn FindActCtxSectionStringW(_flags: u32, _extension: usize, section: u32, _text: *const u16, data: usize) -> i32 {
    look_up(section, data)
}

#[unsafe(no_mangle)]
pub extern "system" fn FindActCtxSectionStringA(_flags: u32, _extension: usize, section: u32, _text: *const u8, data: usize) -> i32 {
    look_up(section, data)
}

#[unsafe(no_mangle)]
pub extern "system" fn FindActCtxSectionGuid(_flags: u32, _extension: usize, section: u32, _guid: usize, data: usize) -> i32 {
    look_up(section, data)
}

/// The settings of a manifest are read by those they are for, from the
/// program's own; none is found here.
#[unsafe(no_mangle)]
pub extern "system" fn QueryActCtxSettingsW(_flags: u32, _context: usize, _space: *const u16, _name: *const u16, _out: *mut u16, _size: usize, _needed: *mut usize) -> i32 {
    refuse(ERROR_SXS_KEY_NOT_FOUND)
}

/// ACTIVATION_CONTEXT_DETAILED_INFORMATION of a context at `at`, with the
/// texts behind it.
fn detailed(path: Option<&[u16]>, at: usize) -> Vec<u8> {
    const WIN32_FILE: u32 = 2;
    const NONE: u32 = 1;
    const HEADER: usize = 64;
    let Some(path) = path else { return alloc::vec![0; HEADER] };
    let folder = &path[..path.iter().rposition(|&c| is_sep(c)).map_or(0, |i| i + 1)];
    let units = |s: &[u16]| s.len() as u32;
    // Flags, format, assemblies, then each path's kind and length.
    let numbers = [0, 1, 1, WIN32_FILE, units(path), NONE, 0, WIN32_FILE, units(folder), 0];
    let mut out: Vec<u8> = numbers.iter().flat_map(|n| n.to_le_bytes()).collect();
    let first = at + HEADER;
    for text in [first, 0, first + (path.len() + 1) * 2] {
        out.extend(text.to_le_bytes());
    }
    for text in [path, folder] {
        out.extend(text.iter().chain(&[0]).flat_map(|c| c.to_le_bytes()));
    }
    out
}

/// # Safety
/// `out` has `size` bytes; `needed` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn QueryActCtxW(flags: u32, context: usize, _part: *const u32, class: u32, out: *mut u8, size: usize, needed: *mut usize) -> i32 {
    const QUERY_ACTCTX_FLAG_USE_ACTIVE_ACTCTX: u32 = 4;
    const QUERY_ACTCTX_FLAG_ACTCTX_IS_HMODULE: u32 = 8;
    const QUERY_ACTCTX_FLAG_ACTCTX_IS_ADDRESS: u32 = 0x10;
    const QUERY_ACTCTX_FLAG_NO_ADDREF: u32 = 0x8000_0000;
    const BASIC: u32 = 1;
    const DETAILED: u32 = 2;
    const RUN_LEVEL: u32 = 5;
    /// The last class, SupportedOsHighestVersion..., that is documented.
    const LAST: u32 = 7;
    let context = match flags & !QUERY_ACTCTX_FLAG_NO_ADDREF {
        0 => context,
        QUERY_ACTCTX_FLAG_USE_ACTIVE_ACTCTX => current(),
        kind @ (QUERY_ACTCTX_FLAG_ACTCTX_IS_HMODULE | QUERY_ACTCTX_FLAG_ACTCTX_IS_ADDRESS) => {
            // Modules have no context of their own.
            const FROM_ADDRESS_UNCHANGED: u32 = 6;
            let mut module = 0;
            // SAFETY: a valid out pointer; the address is only looked for.
            if unsafe { crate::process::GetModuleHandleExW(FROM_ADDRESS_UNCHANGED, context as *const u16, &mut module) } == 0 {
                return 0;
            }
            if kind == QUERY_ACTCTX_FLAG_ACTCTX_IS_HMODULE && module != context {
                return refuse(crate::error::ERROR_MOD_NOT_FOUND);
            }
            0
        }
        _ => return refuse(ERROR_INVALID_PARAMETER),
    };
    let Some(path) = STATE.with(|s| {
        let found = s.contexts.iter().find(|c| c.handle == context).map(|c| c.path.clone());
        (context == 0 || found.is_some()).then_some(found)
    }) else {
        return refuse(ERROR_INVALID_HANDLE);
    };
    let answer = match class {
        // The handle, and no flags.
        BASIC => [context.to_le_bytes(), [0; 8]].concat(),
        DETAILED => detailed(path.as_deref(), out as usize),
        // ACTIVATION_CONTEXT_RUN_LEVEL_INFORMATION: nothing is asked for.
        RUN_LEVEL => alloc::vec![0; 12],
        1..=LAST => return refuse(ERROR_NOT_SUPPORTED),
        _ => return refuse(ERROR_INVALID_PARAMETER),
    };
    if !needed.is_null() {
        // SAFETY: the caller's contract.
        unsafe { needed.write_unaligned(answer.len()) };
    }
    if out.is_null() || size < answer.len() {
        return refuse(ERROR_INSUFFICIENT_BUFFER);
    }
    // SAFETY: it fits.
    unsafe { core::ptr::copy_nonoverlapping(answer.as_ptr(), out, answer.len()) };
    if class == BASIC && flags & QUERY_ACTCTX_FLAG_NO_ADDREF == 0 {
        AddRefActCtx(context);
    }
    1
}
