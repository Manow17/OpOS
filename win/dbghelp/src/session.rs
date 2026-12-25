//! The processes a program looks at (SymInitialize to SymCleanup), each
//! with its list of modules and a path to look for symbols in, which OpOS
//! only keeps.
//!
//! Measured on Windows: a second SymInitialize succeeds and wants its own
//! SymCleanup, but fails if it asks for the modules; without a session
//! everything is ERROR_INVALID_HANDLE; an address in no known module is
//! ERROR_MOD_NOT_FOUND.

use crate::image::{self, Image};
use crate::sys::{self, ERROR_INVALID_HANDLE, ERROR_INVALID_PARAMETER, ERROR_MOD_NOT_FOUND, ERROR_PATH_NOT_FOUND, Lock, status};
use alloc::boxed::Box;
use alloc::vec::Vec;
use opos_rtl::unwind::Function;
use opos_shelltext::{Unit, fill};

/// PSYMBOL_FUNCENTRY_CALLBACK64: process, address, the program's own value.
pub type FunctionEntries = unsafe extern "system" fn(usize, u64, u64) -> usize;

pub struct Module {
    pub base: u64,
    pub size: u32,
    pub path: Vec<u16>,
    /// The file's name without its extension.
    pub name: Vec<u16>,
    /// Read when somebody asks; none if it cannot be.
    image: Option<Option<Image>>,
    /// Its bytes, if it came from a file and does not lie in the process.
    file: Option<Vec<u8>>,
}

pub struct Session {
    process: usize,
    /// How many SymCleanup calls end it.
    opened: u32,
    path: Vec<u16>,
    modules: Vec<Module>,
    pub entries: Option<(FunctionEntries, u64)>,
    /// The last function entry of another process that was asked for.
    pub entry: Box<Function>,
}

static SESSIONS: Lock<Vec<Session>> = Lock::new(Vec::new());

/// SYMOPT_UNDNAME: C++ names as they were written.
pub const UNDECORATE: u32 = 2;
/// SYMOPT_CASE_INSENSITIVE.
pub const ANY_CASE: u32 = 1;
static OPTIONS: Lock<u32> = Lock::new(UNDECORATE);

pub fn options() -> u32 {
    *OPTIONS.lock()
}

impl Module {
    fn new(base: u64, size: u32, path: Vec<u16>, file: Option<Vec<u8>>) -> Self {
        let separators = [b'\\', b'/'].map(u16::from);
        let name = path.rsplit(|c| separators.contains(c)).next().unwrap_or_default();
        let end = name.iter().rposition(|&c| c == u16::from(b'.')).unwrap_or(name.len());
        Self { base, size, name: name[..end].to_vec(), path, image: None, file }
    }

    /// Its headers and symbols.
    pub fn image(&mut self, process: usize) -> Option<&Image> {
        let (base, file) = (self.base, self.file.take());
        let read = || match file {
            Some(bytes) => image::filed(&bytes),
            None => image::mapped(process, base),
        };
        self.image.get_or_insert_with(read).as_ref()
    }

    pub fn holds(&self, address: u64) -> bool {
        address.checked_sub(self.base).is_some_and(|at| at < u64::from(self.size))
    }
}

impl Session {
    pub fn modules(&mut self) -> &mut [Module] {
        &mut self.modules
    }

    pub fn module_of(&mut self, address: u64) -> Result<&mut Module, u32> {
        self.modules.iter_mut().find(|m| m.holds(address)).ok_or(ERROR_MOD_NOT_FOUND)
    }

    /// Adds the process's modules that are not known yet.
    fn refresh(&mut self) {
        for info in sys::modules(self.process) {
            let base = info.base as u64;
            if self.modules.iter().all(|m| m.base != base) {
                self.modules.push(Module::new(base, info.size, sys::module_path(self.process, info.base), None));
            }
        }
    }
}

/// Looks at a process's session. No program code may run in `f`: the lock is
/// held.
pub fn with<T>(process: usize, f: impl FnOnce(&mut Session) -> Result<T, u32>) -> Result<T, u32> {
    let mut sessions = SESSIONS.lock();
    f(sessions.iter_mut().find(|s| s.process == process).ok_or(ERROR_INVALID_HANDLE)?)
}

#[unsafe(no_mangle)]
pub extern "system" fn SymGetOptions() -> u32 {
    options()
}

/// Only two of the options change anything here: undecorated names, and
/// names in any case.
#[unsafe(no_mangle)]
pub extern "system" fn SymSetOptions(options: u32) -> u32 {
    *OPTIONS.lock() = options;
    options
}

/// # Safety
/// `path` is null or NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SymInitialize(process: usize, path: *const u8, all: i32) -> i32 {
    // SAFETY: the caller's word.
    initialize(process, unsafe { Unit::read(path) }, all)
}

/// # Safety
/// `path` is null or NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SymInitializeW(process: usize, path: *const u16, all: i32) -> i32 {
    // SAFETY: the caller's word.
    initialize(process, unsafe { Unit::read(path) }, all)
}

fn initialize(process: usize, path: Vec<u16>, all: i32) -> i32 {
    let mut sessions = SESSIONS.lock();
    if let Some(session) = sessions.iter_mut().find(|s| s.process == process) {
        if all != 0 {
            return status(Err(ERROR_INVALID_PARAMETER));
        }
        session.opened += 1;
        return 1;
    }
    // Where Windows looks when nobody says where.
    let path = if path.is_empty() { alloc::vec![u16::from(b'.')] } else { path };
    let entry = Box::new(Function { begin: 0, end: 0, unwind: 0 });
    let mut session = Session { process, opened: 1, path, modules: Vec::new(), entries: None, entry };
    if all != 0 {
        session.refresh();
    }
    sessions.push(session);
    1
}

#[unsafe(no_mangle)]
pub extern "system" fn SymCleanup(process: usize) -> i32 {
    let mut sessions = SESSIONS.lock();
    let Some(i) = sessions.iter().position(|s| s.process == process) else { return status(Err(ERROR_INVALID_HANDLE)) };
    sessions[i].opened -= 1;
    if sessions[i].opened == 0 {
        sessions.swap_remove(i);
    }
    1
}

#[unsafe(no_mangle)]
pub extern "system" fn SymRefreshModuleList(process: usize) -> i32 {
    status(with(process, |s| {
        s.refresh();
        Ok(())
    }))
}

/// Empty if it does not fit.
///
/// # Safety
/// `to` has `size` units.
unsafe fn get_path<T: Unit>(process: usize, to: *mut T, size: u32) -> i32 {
    if to.is_null() || size == 0 {
        return status(Err(ERROR_INVALID_PARAMETER));
    }
    // SAFETY: the caller's word.
    let to = unsafe { core::slice::from_raw_parts_mut(to, size as usize) };
    status(with(process, |s| {
        let fits = T::of(&s.path).len() < to.len();
        fill(if fits { s.path.as_slice() } else { &[] }, to);
        Ok(())
    }))
}

/// # Safety
/// `to` has `size` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SymGetSearchPath(process: usize, to: *mut u8, size: u32) -> i32 {
    // SAFETY: the caller's word.
    unsafe { get_path(process, to, size) }
}

/// # Safety
/// `to` has `size` units.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SymGetSearchPathW(process: usize, to: *mut u16, size: u32) -> i32 {
    // SAFETY: the caller's word.
    unsafe { get_path(process, to, size) }
}

fn set_path(process: usize, path: Vec<u16>) -> i32 {
    status(with(process, |s| {
        s.path = path;
        Ok(())
    }))
}

/// # Safety
/// `path` is null or NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SymSetSearchPath(process: usize, path: *const u8) -> i32 {
    // SAFETY: the caller's word.
    set_path(process, unsafe { Unit::read(path) })
}

/// # Safety
/// `path` is null or NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SymSetSearchPathW(process: usize, path: *const u16) -> i32 {
    // SAFETY: the caller's word.
    set_path(process, unsafe { Unit::read(path) })
}

/// The start of the known module with the address, 0 for none.
#[unsafe(no_mangle)]
pub extern "system" fn SymGetModuleBase64(process: usize, address: u64) -> u64 {
    match with(process, |s| Ok(s.module_of(address).map_or(0, |m| m.base))) {
        Ok(base) => base,
        Err(e) => {
            sys::set_error(e);
            0
        }
    }
}

/// Adds a module: one that lies in the process at `base`, or else a file as
/// if it lay there (at the place it was made for, if `base` is 0). 0 with no
/// error if it is known already.
///
/// # Safety
/// The strings are null or NUL-terminated.
unsafe fn load<T: Unit>(process: usize, file: usize, path: *const T, name: *const T, base: u64, size: u32) -> u64 {
    // SAFETY: the caller's word.
    let (path, name) = unsafe { (T::read(path), T::read(name)) };
    let added = with(process, |s| {
        if s.modules.iter().any(|m| m.base == base) {
            return Ok(0);
        }
        let there = if base == 0 { None } else { image::mapped(process, base) };
        let mut module = if let Some(image) = there {
            Module::new(base, image.headers.size_of_image, path, None)
        } else {
            let bytes = sys::file(file, &path).ok_or(ERROR_PATH_NOT_FOUND)?;
            let headers = image::filed(&bytes).ok_or(sys::ERROR_BAD_EXE_FORMAT)?.headers;
            let base = if base == 0 { headers.image_base } else { base };
            Module::new(base, if size == 0 { headers.size_of_image } else { size }, path, Some(bytes))
        };
        if !name.is_empty() {
            module.name = name;
        }
        let base = module.base;
        s.modules.push(module);
        Ok(base)
    });
    sys::set_error(added.err().unwrap_or(0));
    added.unwrap_or(0)
}

/// # Safety
/// The strings are null or NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SymLoadModule64(process: usize, file: usize, path: *const u8, name: *const u8, base: u64, size: u32) -> u64 {
    // SAFETY: the caller's word.
    unsafe { load(process, file, path, name, base, size) }
}

/// # Safety
/// The strings are null or NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SymLoadModuleEx(
    process: usize,
    file: usize,
    path: *const u8,
    name: *const u8,
    base: u64,
    size: u32,
    _data: usize,
    _flags: u32,
) -> u64 {
    // SAFETY: the caller's word.
    unsafe { load(process, file, path, name, base, size) }
}

/// # Safety
/// The strings are null or NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SymLoadModuleExW(
    process: usize,
    file: usize,
    path: *const u16,
    name: *const u16,
    base: u64,
    size: u32,
    _data: usize,
    _flags: u32,
) -> u64 {
    // SAFETY: the caller's word.
    unsafe { load(process, file, path, name, base, size) }
}

#[unsafe(no_mangle)]
pub extern "system" fn SymUnloadModule64(process: usize, base: u64) -> i32 {
    status(with(process, |s| {
        let i = s.modules.iter().position(|m| m.base == base).ok_or(ERROR_INVALID_PARAMETER)?;
        s.modules.remove(i);
        Ok(())
    }))
}

/// Who knows the functions of code that lies in no module.
#[unsafe(no_mangle)]
pub extern "system" fn SymRegisterFunctionEntryCallback64(process: usize, callback: Option<FunctionEntries>, value: u64) -> i32 {
    status(with(process, |s| {
        s.entries = Some((callback.ok_or(ERROR_INVALID_PARAMETER)?, value));
        Ok(())
    })
    .map_err(|_| ERROR_INVALID_PARAMETER))
}

/// Nothing here ever has something to tell or ask: there are no symbol files
/// to look for.
#[unsafe(no_mangle)]
pub extern "system" fn SymRegisterCallback64(process: usize, _callback: usize, _value: u64) -> i32 {
    status(with(process, |_| Ok(())))
}

#[unsafe(no_mangle)]
pub extern "system" fn SymRegisterCallbackW64(process: usize, callback: usize, value: u64) -> i32 {
    SymRegisterCallback64(process, callback, value)
}
