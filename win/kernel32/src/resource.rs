//! Resources: FindResource(Ex), LoadResource, SizeofResource,
//! LockResource, FreeResource and the enumerations (EnumResourceTypes,
//! EnumResourceNames, EnumResourceLanguages and their Ex forms), built as
//! on Windows on ntdll's LdrFindResource_U, LdrAccessResource and
//! LdrFindResourceDirectory_U.
//!
//! A module handle may be NULL (the program), a module, or a data-file
//! handle from LoadLibraryEx. Types and names are numbers
//! (MAKEINTRESOURCE), `"#123"` (a decimal number, as RtlCharToInteger
//! reads it; above 0xFFFF is ERROR_INVALID_PARAMETER), or names, which are
//! looked up in upper case (resource compilers store them so; the result
//! is that names match without case). A language of 0 asks for
//! FindResource's own choice (see `opos_rtl::pe::res::Tree::find_language`).
//!
//! Enumerations go through the directory in its order (names first, then
//! numbers), one entry at a time, and stop with
//! ERROR_RESOURCE_ENUM_USER_STOP when the callback returns FALSE. The callbacks get the module handle as given; the
//! ANSI ones get the type and name as looked up (upper case, `"#n"` as a
//! number), the wide ones the caller's own. There are no .mui files: the
//! Ex forms enumerate the module itself (RESOURCE_ENUM_LN) and find
//! nothing for RESOURCE_ENUM_MUI alone (ERROR_MUI_FILE_NOT_FOUND).

use crate::error::{ERROR_INVALID_PARAMETER, SetLastError, fail};
use crate::nt;
use alloc::vec::Vec;
use opos_rtl::pe::res::{Key, Tree};

const ERROR_NOACCESS: u32 = 998;
const ERROR_MUI_FILE_NOT_FOUND: u32 = 15100;
const ERROR_RESOURCE_ENUM_USER_STOP: u32 = 15106;
const RESOURCE_ENUM_LN: u32 = 0x1;
/// LN, MUI, MUI_SYSTEM and VALIDATE.
const RESOURCE_ENUM_FLAGS: u32 = 0xF;

/// The module a handle stands for (NULL: the program).
fn module(h: usize) -> usize {
    if h == 0 { crate::process::GetModuleHandleW(core::ptr::null()) } else { h }
}

/// A type or name as ntdll takes it.
enum ResId {
    Num(u16),
    /// Upper case, NUL-terminated.
    Name(Vec<u16>),
}

impl ResId {
    fn raw(&self) -> usize {
        match self {
            ResId::Num(n) => usize::from(*n),
            ResId::Name(s) => s.as_ptr() as usize,
        }
    }

    /// The form an ANSI callback gets (the name converted back, NUL
    /// terminated).
    fn ansi(&self) -> AnsiId {
        match self {
            ResId::Num(n) => AnsiId::Num(*n),
            ResId::Name(s) => {
                let mut a = crate::nls::to_ansi(&s[..s.len() - 1]);
                a.push(0);
                AnsiId::Name(a)
            }
        }
    }
}

enum AnsiId {
    Num(u16),
    Name(Vec<u8>),
}

impl AnsiId {
    fn raw(&self) -> *const u8 {
        match self {
            AnsiId::Num(n) => usize::from(*n) as *const u8,
            AnsiId::Name(s) => s.as_ptr(),
        }
    }
}

/// `"#..."` after the `#`: a decimal number as RtlCharToInteger reads it
/// (blanks first, one sign, digits up to the first other character,
/// wrapping at 32 bits).
fn decimal(s: &[u16]) -> u32 {
    let mut i = 0;
    while i < s.len() && s[i] <= u16::from(b' ') {
        i += 1;
    }
    let mut negative = false;
    if i < s.len() && (s[i] == u16::from(b'-') || s[i] == u16::from(b'+')) {
        negative = s[i] == u16::from(b'-');
        i += 1;
    }
    let mut v = 0u32;
    while i < s.len() && (u16::from(b'0')..=u16::from(b'9')).contains(&s[i]) {
        v = v.wrapping_mul(10).wrapping_add(u32::from(s[i] - u16::from(b'0')));
        i += 1;
    }
    if negative { v.wrapping_neg() } else { v }
}

/// A type or name from its wide form: Err(ERROR_INVALID_PARAMETER) for a
/// `"#n"` above 0xFFFF.
fn id_from(s: &[u16]) -> Result<ResId, u32> {
    if s.first() == Some(&u16::from(b'#')) {
        let v = decimal(&s[1..]);
        return if v > 0xFFFF { Err(ERROR_INVALID_PARAMETER) } else { Ok(ResId::Num(v as u16)) };
    }
    let mut n: Vec<u16> = s.iter().map(|&c| opos_rtl::nls::upper(c)).collect();
    n.push(0);
    Ok(ResId::Name(n))
}

fn id_w(p: *const u16) -> Result<ResId, u32> {
    if (p as usize) >> 16 == 0 {
        return Ok(ResId::Num(p as usize as u16));
    }
    id_from(crate::file::wide_z(p))
}

fn id_a(p: *const u8) -> Result<ResId, u32> {
    if (p as usize) >> 16 == 0 {
        return Ok(ResId::Num(p as usize as u16));
    }
    id_from(&crate::nls::from_ansi(ansi_z(p)))
}

fn ansi_z(p: *const u8) -> &'static [u8] {
    let mut n = 0;
    // SAFETY: the caller's NUL-terminated string.
    while unsafe { p.add(n).read() } != 0 {
        n += 1;
    }
    // SAFETY: `n` bytes.
    unsafe { core::slice::from_raw_parts(p, n) }
}

fn find(module_handle: usize, ty: Result<ResId, u32>, name: Result<ResId, u32>, lang: u16) -> usize {
    let (ty, name) = match (ty, name) {
        (Ok(t), Ok(n)) => (t, n),
        (Err(e), _) | (_, Err(e)) => {
            SetLastError(e);
            return 0;
        }
    };
    let path = [ty.raw(), name.raw(), usize::from(lang)];
    let mut entry = 0usize;
    // SAFETY: a three-level path whose names live until the call returns.
    let s = unsafe { nt::LdrFindResource_U(module(module_handle), path.as_ptr(), 3, &mut entry) };
    if s < 0 {
        fail(s);
        return 0;
    }
    entry
}

#[unsafe(no_mangle)]
pub extern "system" fn FindResourceExW(module: usize, ty: *const u16, name: *const u16, lang: u16) -> usize {
    find(module, id_w(ty), id_w(name), lang)
}

#[unsafe(no_mangle)]
pub extern "system" fn FindResourceW(module: usize, name: *const u16, ty: *const u16) -> usize {
    FindResourceExW(module, ty, name, 0)
}

#[unsafe(no_mangle)]
pub extern "system" fn FindResourceExA(module: usize, ty: *const u8, name: *const u8, lang: u16) -> usize {
    find(module, id_a(ty), id_a(name), lang)
}

#[unsafe(no_mangle)]
pub extern "system" fn FindResourceA(module: usize, name: *const u8, ty: *const u8) -> usize {
    FindResourceExA(module, ty, name, 0)
}

/// The data and size of resource `entry` (from FindResource).
fn access(module_handle: usize, entry: usize) -> Option<(usize, u32)> {
    if entry == 0 {
        SetLastError(ERROR_INVALID_PARAMETER);
        return None;
    }
    let (mut at, mut size) = (0usize, 0u32);
    // SAFETY: valid out pointers; ntdll checks the entry.
    let s = unsafe { nt::LdrAccessResource(module(module_handle), entry, &mut at, &mut size) };
    if s < 0 {
        fail(s);
        return None;
    }
    Some((at, size))
}

/// LoadResource: the address of the resource's data (in the module; it is
/// never copied, so LockResource gives it back and FreeResource has
/// nothing to do).
#[unsafe(no_mangle)]
pub extern "system" fn LoadResource(module: usize, entry: usize) -> usize {
    access(module, entry).map_or(0, |(at, _)| at)
}

#[unsafe(no_mangle)]
pub extern "system" fn SizeofResource(module: usize, entry: usize) -> u32 {
    access(module, entry).map_or(0, |(_, size)| size)
}

#[unsafe(no_mangle)]
pub extern "system" fn LockResource(data: usize) -> usize {
    data
}

/// FreeResource: FALSE, as on Windows (resources are not freed).
#[unsafe(no_mangle)]
pub extern "system" fn FreeResource(_data: usize) -> i32 {
    0
}

// ------------------------------------------------------- enumeration ----

/// A table of a module's resource directory, read entry by entry (as
/// Windows does: a table may name a great many entries, each by a long
/// name, so nothing is gathered first).
struct Dir {
    tree: Tree<'static>,
    table: u32,
    /// The status of a read past the directory.
    past: i32,
}

impl Dir {
    fn count(&self) -> Result<u32, i32> {
        self.tree.count(self.table).map_err(|_| self.past)
    }

    /// Entry `i`: its number, or its name (a NUL-terminated copy).
    fn entry(&self, i: u32) -> Result<Entry, i32> {
        let e = self.tree.entry(self.table, i).map_err(|_| self.past)?;
        match e.key {
            Key::Num(n) => Ok(Entry::Num(n)),
            Key::Name(at) => {
                let mut v = self.tree.name(at).map_err(|_| self.past)?;
                v.push(0);
                Ok(Entry::Name(v))
            }
        }
    }
}

/// The table the directory `path` leads to in `module`.
fn directory(module_handle: usize, path: &[usize]) -> Result<Dir, i32> {
    let m = module(module_handle);
    let (mut root, mut size, mut past) = (0usize, 0usize, 0i32);
    // SAFETY: valid out pointers.
    let s = unsafe { nt::OpLdrResourceTree(m, &mut root, &mut size, &mut past) };
    if s < 0 {
        return Err(s);
    }
    let mut dir = 0usize;
    // SAFETY: a path of `path.len()` entries; a valid out pointer.
    let s = unsafe { nt::LdrFindResourceDirectory_U(m, path.as_ptr(), path.len() as u32, &mut dir) };
    if s < 0 {
        return Err(s);
    }
    // SAFETY: ntdll checked the directory readable; the module stays loaded
    // while the caller enumerates it.
    let tree = Tree::new(unsafe { core::slice::from_raw_parts(root as *const u8, size) });
    Ok(Dir { tree, table: (dir - root) as u32, past })
}

enum Entry {
    Num(u16),
    Name(Vec<u16>),
}

impl Entry {
    fn wide(&self) -> usize {
        match self {
            Entry::Num(n) => usize::from(*n),
            Entry::Name(v) => v.as_ptr() as usize,
        }
    }

    fn number(&self) -> u16 {
        match self {
            Entry::Num(n) => *n,
            Entry::Name(_) => 0,
        }
    }

    fn ansi(&self) -> AnsiId {
        match self {
            Entry::Num(n) => AnsiId::Num(*n),
            Entry::Name(v) => {
                let mut a = crate::nls::to_ansi(&v[..v.len() - 1]);
                a.push(0);
                AnsiId::Name(a)
            }
        }
    }
}

/// Runs an enumeration: the directory's entries through `each` (which
/// calls the program's callback and says whether to go on). `languages`:
/// success sets the last error to 0 (EnumResourceLanguages does; the
/// others leave it).
fn enumerate(module_handle: usize, path: &[usize], has_callback: bool, languages: bool, mut each: impl FnMut(&Entry) -> bool) -> i32 {
    let (dir, count) = match directory(module_handle, path).and_then(|d| d.count().map(|n| (d, n))) {
        Ok(x) => x,
        Err(s) => return fail(s),
    };
    if !has_callback && count > 0 {
        SetLastError(ERROR_NOACCESS);
        return 0;
    }
    for i in 0..count {
        let e = match dir.entry(i) {
            Ok(e) => e,
            Err(s) => return fail(s),
        };
        if !each(&e) {
            SetLastError(ERROR_RESOURCE_ENUM_USER_STOP);
            return 0;
        }
    }
    if languages {
        SetLastError(0);
    }
    1
}

/// The Ex forms' flags: Ok if the module's own resources are to be
/// enumerated.
fn ex_flags(flags: u32) -> Result<(), u32> {
    if flags & !RESOURCE_ENUM_FLAGS != 0 {
        return Err(ERROR_INVALID_PARAMETER);
    }
    if flags != 0 && flags & RESOURCE_ENUM_LN == 0 {
        return Err(ERROR_MUI_FILE_NOT_FOUND);
    }
    Ok(())
}

fn refuse(e: u32) -> i32 {
    SetLastError(e);
    0
}

pub type TypeProcW = extern "system" fn(usize, *const u16, isize) -> i32;
pub type TypeProcA = extern "system" fn(usize, *const u8, isize) -> i32;
pub type NameProcW = extern "system" fn(usize, *const u16, *const u16, isize) -> i32;
pub type NameProcA = extern "system" fn(usize, *const u8, *const u8, isize) -> i32;
pub type LangProcW = extern "system" fn(usize, *const u16, *const u16, u16, isize) -> i32;
pub type LangProcA = extern "system" fn(usize, *const u8, *const u8, u16, isize) -> i32;

#[unsafe(no_mangle)]
pub extern "system" fn EnumResourceTypesExW(module: usize, f: Option<TypeProcW>, param: isize, flags: u32, _lang: u16) -> i32 {
    if let Err(e) = ex_flags(flags) {
        return refuse(e);
    }
    enumerate(module, &[], f.is_some(), false, |e| f.is_some_and(|f| f(module, e.wide() as *const u16, param) != 0))
}

#[unsafe(no_mangle)]
pub extern "system" fn EnumResourceTypesW(module: usize, f: Option<TypeProcW>, param: isize) -> i32 {
    EnumResourceTypesExW(module, f, param, RESOURCE_ENUM_LN, 0)
}

#[unsafe(no_mangle)]
pub extern "system" fn EnumResourceTypesExA(module: usize, f: Option<TypeProcA>, param: isize, flags: u32, _lang: u16) -> i32 {
    if let Err(e) = ex_flags(flags) {
        return refuse(e);
    }
    enumerate(module, &[], f.is_some(), false, |e| f.is_some_and(|f| f(module, e.ansi().raw(), param) != 0))
}

#[unsafe(no_mangle)]
pub extern "system" fn EnumResourceTypesA(module: usize, f: Option<TypeProcA>, param: isize) -> i32 {
    EnumResourceTypesExA(module, f, param, RESOURCE_ENUM_LN, 0)
}

#[unsafe(no_mangle)]
pub extern "system" fn EnumResourceNamesExW(module: usize, ty: *const u16, f: Option<NameProcW>, param: isize, flags: u32, _lang: u16) -> i32 {
    if let Err(e) = ex_flags(flags) {
        return refuse(e);
    }
    let t = match id_w(ty) {
        Ok(t) => t,
        Err(e) => return refuse(e),
    };
    enumerate(module, &[t.raw()], f.is_some(), false, |e| f.is_some_and(|f| f(module, ty, e.wide() as *const u16, param) != 0))
}

#[unsafe(no_mangle)]
pub extern "system" fn EnumResourceNamesW(module: usize, ty: *const u16, f: Option<NameProcW>, param: isize) -> i32 {
    EnumResourceNamesExW(module, ty, f, param, RESOURCE_ENUM_LN, 0)
}

#[unsafe(no_mangle)]
pub extern "system" fn EnumResourceNamesExA(module: usize, ty: *const u8, f: Option<NameProcA>, param: isize, flags: u32, _lang: u16) -> i32 {
    if let Err(e) = ex_flags(flags) {
        return refuse(e);
    }
    let t = match id_a(ty) {
        Ok(t) => t,
        Err(e) => return refuse(e),
    };
    let ta = t.ansi();
    enumerate(module, &[t.raw()], f.is_some(), false, |e| f.is_some_and(|f| f(module, ta.raw(), e.ansi().raw(), param) != 0))
}

#[unsafe(no_mangle)]
pub extern "system" fn EnumResourceNamesA(module: usize, ty: *const u8, f: Option<NameProcA>, param: isize) -> i32 {
    EnumResourceNamesExA(module, ty, f, param, RESOURCE_ENUM_LN, 0)
}

#[unsafe(no_mangle)]
pub extern "system" fn EnumResourceLanguagesExW(module: usize, ty: *const u16, name: *const u16, f: Option<LangProcW>, param: isize, flags: u32, _lang: u16) -> i32 {
    if let Err(e) = ex_flags(flags) {
        return refuse(e);
    }
    let (t, n) = match (id_w(ty), id_w(name)) {
        (Ok(t), Ok(n)) => (t, n),
        (Err(e), _) | (_, Err(e)) => return refuse(e),
    };
    enumerate(module, &[t.raw(), n.raw()], f.is_some(), true, |e| f.is_some_and(|f| f(module, ty, name, e.number(), param) != 0))
}

#[unsafe(no_mangle)]
pub extern "system" fn EnumResourceLanguagesW(module: usize, ty: *const u16, name: *const u16, f: Option<LangProcW>, param: isize) -> i32 {
    EnumResourceLanguagesExW(module, ty, name, f, param, RESOURCE_ENUM_LN, 0)
}

#[unsafe(no_mangle)]
pub extern "system" fn EnumResourceLanguagesExA(module: usize, ty: *const u8, name: *const u8, f: Option<LangProcA>, param: isize, flags: u32, _lang: u16) -> i32 {
    if let Err(e) = ex_flags(flags) {
        return refuse(e);
    }
    let (t, n) = match (id_a(ty), id_a(name)) {
        (Ok(t), Ok(n)) => (t, n),
        (Err(e), _) | (_, Err(e)) => return refuse(e),
    };
    let (ta, na) = (t.ansi(), n.ansi());
    enumerate(module, &[t.raw(), n.raw()], f.is_some(), true, |e| f.is_some_and(|f| f(module, ta.raw(), na.raw(), e.number(), param) != 0))
}

#[unsafe(no_mangle)]
pub extern "system" fn EnumResourceLanguagesA(module: usize, ty: *const u8, name: *const u8, f: Option<LangProcA>, param: isize) -> i32 {
    EnumResourceLanguagesExA(module, ty, name, f, param, RESOURCE_ENUM_LN, 0)
}
