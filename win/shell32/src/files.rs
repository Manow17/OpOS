//! Making folders (SHCreateDirectoryEx) and working on many files at once
//! (SHFileOperation).
//!
//! Measured on Windows 11 (win/tests/c/shfileop.c, shfolder.c):
//!
//! * SHCreateDirectoryEx makes the folders above the one asked for; a path
//!   that is not whole is ERROR_BAD_PATHNAME, one too long for
//!   CreateDirectory what that says. It returns the error and sets it.
//! * SHFileOperation returns an error of its own or of the file system's:
//!   a source that is not there ERROR_FILE_NOT_FOUND, one in a folder that
//!   is not there [`DE_INVALIDFILES`], a file onto itself [`DE_SAMEFILE`]
//!   (moving it to its name in another case is fine), a folder into itself
//!   [`DE_DESTSUBTREE`]. Wildcards that match nothing are no error;
//! * several sources, or wildcards, go into the destination as a folder,
//!   which is made; one goes into it if it is a folder that is there, else
//!   takes its name. The folders above the destination are made. Files that
//!   are in the way are replaced, read-only or not; folders are merged. All
//!   sources are looked for before anything but that folder is made; the
//!   first error ends it. What was tried sets the last error to 0, however
//!   it went; bad arguments leave it alone.
//!
//! There is no progress window and no recycle bin: what is deleted is gone,
//! as on Windows's drives without one (FOF_ALLOWUNDO changes nothing). Where
//! Windows asks before it deletes or replaces (no FOF_NOCONFIRMATION), a
//! message box asks. The list of new names FOF_WANTMAPPINGHANDLE asks for is
//! never made: the pointer is null, as when no name was changed.

use crate::sys::*;
use alloc::vec::Vec;
use opos_shelltext::{from_ansi, narrow, same, utf16, wide, zero_ended};

/// SHFileOperation's own errors.
const DE_SAMEFILE: u32 = 0x71;
const DE_MANYSRC1DEST: u32 = 0x72;
const DE_DIFFERENTDIR: u32 = 0x73;
const DE_DESTSUBTREE: u32 = 0x76;
const DE_INVALIDFILES: u32 = 0x7C;
const DE_FLDDESTISFILE: u32 = 0x7E;
const ERROR_NOT_SAME_DEVICE: u32 = 17;

const FO_MOVE: u32 = 1;
const FO_COPY: u32 = 2;
const FO_DELETE: u32 = 3;
const FO_RENAME: u32 = 4;

const FOF_MULTIDESTFILES: u16 = 0x1;
const FOF_RENAMEONCOLLISION: u16 = 0x8;
const FOF_NOCONFIRMATION: u16 = 0x10;
const FOF_FILESONLY: u16 = 0x80;

const MOVEFILE_REPLACE_EXISTING: u32 = 0x1;
const MOVEFILE_COPY_ALLOWED: u32 = 0x2;

const MB_YESNO: u32 = 0x4;
const MB_ICONWARNING: u32 = 0x30;
const IDYES: i32 = 6;

const STAR: u16 = b'*' as u16;
const QUESTION: u16 = b'?' as u16;

/// The last error after a call that failed, 0 after one that did not.
fn outcome(ok: i32) -> u32 {
    if ok != 0 { 0 } else { last_error() }
}

// ------------------------------------------------------------- folders ----

fn make(path: &[u16]) -> u32 {
    let z = zero_ended(path);
    // SAFETY: a NUL-terminated string.
    outcome(unsafe { CreateDirectoryW(z.as_ptr(), 0) })
}

/// Makes folder `path` and those above it that are missing; 0, or the error
/// (ERROR_ALREADY_EXISTS too).
pub fn make_all(path: &[u16]) -> u32 {
    let e = make(path);
    if e != ERROR_PATH_NOT_FOUND {
        return e;
    }
    match split(path) {
        Some((above, _)) if matches!(make_all(above), 0 | ERROR_ALREADY_EXISTS) => make(path),
        _ => e,
    }
}

/// SHCreateDirectoryEx's work: 0 or the error, which is also set.
fn create_directory(path: &[u16]) -> i32 {
    let whole = matches!(path, [BACKSLASH, ..] | [_, COLON, ..]);
    let e = if whole { make_all(path) } else { ERROR_BAD_PATHNAME };
    set_error(e);
    e as i32
}

/// SHCreateDirectoryExW. Security attributes are taken as none: OpOS's files
/// have none.
///
/// # Safety
/// `path` is null or a NUL-terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHCreateDirectoryExW(_owner: usize, path: *const u16, _security: usize) -> i32 {
    // SAFETY: the caller's string.
    create_directory(unsafe { wide(path) })
}

/// SHCreateDirectoryExA.
///
/// # Safety
/// `path` is null or a NUL-terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHCreateDirectoryExA(_owner: usize, path: *const u8, _security: usize) -> i32 {
    // SAFETY: the caller's string.
    create_directory(&from_ansi(unsafe { narrow(path) }))
}

/// SHCreateDirectory: ordinal 165.
///
/// # Safety
/// `path` is null or a NUL-terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHCreateDirectory(_owner: usize, path: *const u16) -> i32 {
    // SAFETY: the caller's string.
    create_directory(unsafe { wide(path) })
}

// -------------------------------------------------------- single steps ----

/// Makes a read-only file or folder writable; false if it was.
fn unprotect(path: &[u16]) -> bool {
    let Ok(a) = attributes(path) else { return false };
    if a & FILE_ATTRIBUTE_READONLY == 0 {
        return false;
    }
    let z = zero_ended(path);
    // SAFETY: a NUL-terminated string.
    unsafe { SetFileAttributesW(z.as_ptr(), FILE_ATTRIBUTE_NORMAL) != 0 }
}

/// Runs `step`; if access is denied because `path` is read-only, once more
/// without that.
fn insist(path: &[u16], step: impl Fn() -> u32) -> Result<(), u32> {
    let mut e = step();
    if e == ERROR_ACCESS_DENIED && unprotect(path) {
        e = step();
    }
    if e == 0 { Ok(()) } else { Err(e) }
}

/// Deletes a file, or a folder with all that is in it. What a link leads to
/// stays.
fn delete(path: &[u16], a: u32) -> Result<(), u32> {
    let z = zero_ended(path);
    if a & FILE_ATTRIBUTE_DIRECTORY == 0 {
        // SAFETY: a NUL-terminated string.
        return insist(path, || outcome(unsafe { DeleteFileW(z.as_ptr()) }));
    }
    if a & FILE_ATTRIBUTE_REPARSE_POINT == 0 {
        for (name, a) in matches(&join(path, &[STAR])) {
            delete(&join(path, &name), a)?;
        }
    }
    // SAFETY: a NUL-terminated string.
    insist(path, || outcome(unsafe { RemoveDirectoryW(z.as_ptr()) }))
}

/// Copies a file, or a folder with all that is in it, into one that may be
/// there.
fn copy(from: &[u16], a: u32, to: &[u16]) -> Result<(), u32> {
    if a & FILE_ATTRIBUTE_DIRECTORY == 0 {
        let (f, t) = (zero_ended(from), zero_ended(to));
        // SAFETY: NUL-terminated strings.
        return insist(to, || outcome(unsafe { CopyFileW(f.as_ptr(), t.as_ptr(), 0) }));
    }
    if is_file(to) {
        return Err(DE_FLDDESTISFILE);
    }
    match make(to) {
        0 | ERROR_ALREADY_EXISTS => {}
        e => return Err(e),
    }
    for (name, a) in matches(&join(from, &[STAR])) {
        copy(&join(from, &name), a, &join(to, &name))?;
    }
    Ok(())
}

/// Moves a file or a folder; a folder that is there already takes the
/// other's files.
fn relocate(from: &[u16], a: u32, to: &[u16]) -> Result<(), u32> {
    let folder = a & FILE_ATTRIBUTE_DIRECTORY != 0;
    if !(folder && is_folder(to)) || same(from, to) {
        let (f, t) = (zero_ended(from), zero_ended(to));
        // SAFETY: NUL-terminated strings.
        let moved = insist(to, || outcome(unsafe { MoveFileExW(f.as_ptr(), t.as_ptr(), MOVEFILE_REPLACE_EXISTING | MOVEFILE_COPY_ALLOWED) }));
        if !(folder && moved == Err(ERROR_NOT_SAME_DEVICE)) {
            return moved;
        }
    }
    copy(from, a, to)?;
    delete(from, a)
}

// ------------------------------------------------------- the operation ----

/// What SHFileOperation is asked for.
struct Job {
    owner: usize,
    function: u32,
    from: Vec<Vec<u16>>,
    to: Vec<Vec<u16>>,
    flags: u16,
}

/// A source that is there: its path, attributes and own name.
struct Source {
    path: Vec<u16>,
    attributes: u32,
    name: Vec<u16>,
}

fn has_wildcard(path: &[u16]) -> bool {
    path.iter().any(|&c| c == STAR || c == QUESTION)
}

/// Asks the user `text`, unless the program said not to; Err if the answer
/// is no.
fn confirm(job: &Job, text: &str, path: &[u16]) -> Result<(), u32> {
    if job.flags & FOF_NOCONFIRMATION != 0 {
        return Ok(());
    }
    let text = zero_ended(&[&utf16(text)[..], path].concat());
    let caption = zero_ended(&utf16("Files"));
    // SAFETY: NUL-terminated strings.
    let answer = unsafe { MessageBoxW(job.owner, text.as_ptr(), caption.as_ptr(), MB_YESNO | MB_ICONWARNING) };
    if answer == IDYES { Ok(()) } else { Err(ERROR_CANCELLED) }
}

/// Every source of `job`.
fn sources(job: &Job) -> Result<Vec<Source>, u32> {
    let mut found = Vec::new();
    for from in &job.from {
        let path = full_path(from).ok_or(ERROR_INVALID_PARAMETER)?;
        let path = trim(&path);
        let (above, name) = split(path).unwrap_or((path, path));
        if has_wildcard(name) {
            if !is_folder(above) {
                return Err(DE_INVALIDFILES);
            }
            for (name, attributes) in matches(path) {
                if job.flags & FOF_FILESONLY == 0 || attributes & FILE_ATTRIBUTE_DIRECTORY == 0 {
                    found.push(Source { path: join(above, &name), attributes, name });
                }
            }
            continue;
        }
        let attributes = attributes(path).map_err(|e| match e {
            ERROR_PATH_NOT_FOUND => DE_INVALIDFILES,
            ERROR_INVALID_NAME => ERROR_INVALID_PARAMETER,
            e => e,
        })?;
        found.push(Source { path: path.to_vec(), attributes, name: name.to_vec() });
    }
    Ok(found)
}

/// A whole path for destination `to` (none: the current folder), and whether
/// it was written as a folder's.
fn destination(to: Option<&Vec<u16>>) -> Result<(Vec<u16>, bool), u32> {
    let to = to.map_or(&[DOT][..], |t| &t[..]);
    if has_wildcard(to) || to.iter().any(|&c| [b'<', b'>', b'|', b'"'].map(u16::from).contains(&c)) {
        return Err(ERROR_INVALID_NAME);
    }
    let path = full_path(to).ok_or(ERROR_INVALID_NAME)?;
    Ok((trim(&path).to_vec(), path.last() == Some(&BACKSLASH)))
}

/// A name for a copy of `path` that nothing has yet: `a - Copy.txt`, then
/// `a - Copy (2).txt` and on; a folder's name has no extension apart.
fn free_name(path: &[u16], folder: bool) -> Vec<u16> {
    let start = path.iter().rposition(|&c| c == BACKSLASH).map_or(0, |i| i + 1);
    let point = path[start..].iter().rposition(|&c| c == DOT).filter(|_| !folder);
    let (stem, extension) = path.split_at(point.map_or(path.len(), |i| start + i));
    let mut n = 1;
    loop {
        let mark = if n == 1 { utf16(" - Copy") } else { utf16(&alloc::format!(" - Copy ({n})")) };
        let name = [stem, &mark[..], extension].concat();
        if attributes(&name).is_err() {
            return name;
        }
        n += 1;
    }
}

/// Whether `path` is in folder `above`, at any depth.
fn is_within(path: &[u16], above: &[u16]) -> bool {
    path.len() > above.len() && (path[above.len()] == BACKSLASH || above.last() == Some(&BACKSLASH)) && same(&path[..above.len()], above)
}

/// Copies or moves one source to the path `to`.
fn transfer(job: &Job, s: &Source, mut to: Vec<u16>) -> Result<(), u32> {
    let folder = s.attributes & FILE_ATTRIBUTE_DIRECTORY != 0;
    let there = attributes(&to).is_ok();
    if job.flags & FOF_RENAMEONCOLLISION != 0 && there {
        to = free_name(&to, folder);
    } else if s.path == to || job.function == FO_COPY && same(&s.path, &to) {
        return Err(DE_SAMEFILE);
    } else if folder && is_within(&to, &s.path) {
        return Err(DE_DESTSUBTREE);
    } else if there && !folder {
        confirm(job, "Replace this file?\n\n", &to)?;
    }
    if job.function == FO_MOVE { relocate(&s.path, s.attributes, &to) } else { copy(&s.path, s.attributes, &to) }
}

/// Makes the folder `path` and those above it, unless it is there.
fn provide(path: &[u16]) -> Result<(), u32> {
    if is_folder(path) {
        return Ok(());
    }
    match make_all(path) {
        0 => Ok(()),
        ERROR_ALREADY_EXISTS => Err(DE_INVALIDFILES),
        e => Err(e),
    }
}

/// FO_COPY and FO_MOVE with one destination: a folder for several sources
/// or a wildcard, else maybe the new name.
fn transfer_all(job: &Job) -> Result<(), u32> {
    let (to, slash) = destination(job.to.first())?;
    if job.from.len() > 1 || job.from.iter().any(|f| has_wildcard(f)) {
        provide(&to)?;
    }
    let sources = sources(job)?;
    match &sources[..] {
        [s] if !is_folder(&to) => {
            if slash && s.attributes & FILE_ATTRIBUTE_DIRECTORY == 0 {
                return Err(ERROR_DIRECTORY);
            }
            place(job, s, to)
        }
        _ => sources.iter().try_for_each(|s| transfer(job, s, join(&to, &s.name))),
    }
}

/// Copies or moves `s` to the path `to`, making the folders above it.
fn place(job: &Job, s: &Source, to: Vec<u16>) -> Result<(), u32> {
    if let Some((above, _)) = split(&to) {
        provide(above)?;
    }
    transfer(job, s, to)
}

/// FO_RENAME: one source, within its folder.
fn rename(job: &Job, sources: &[Source]) -> Result<(), u32> {
    let [s] = sources else { return Err(DE_MANYSRC1DEST) };
    let (to, _) = destination(job.to.first())?;
    let folder = |p: &[u16]| split(p).map_or(Vec::new(), |(above, _)| above.to_vec());
    if !same(&folder(&s.path), &folder(&to)) {
        return Err(DE_DIFFERENTDIR);
    }
    if s.path == to {
        return Err(DE_SAMEFILE);
    }
    if !same(&s.path, &to) && is_file(&to) {
        confirm(job, "Replace this file?\n\n", &to)?;
    }
    relocate(&s.path, s.attributes, &to)
}

fn run(job: &Job) -> Result<(), u32> {
    if job.from.is_empty() {
        return Ok(());
    }
    match job.function {
        FO_DELETE => {
            let sources = sources(job)?;
            if let Some(first) = sources.first() {
                let text = if sources.len() == 1 { "Delete this for good?\n\n" } else { "Delete several files for good? The first:\n\n" };
                confirm(job, text, &first.path)?;
            }
            sources.iter().try_for_each(|s| delete(&s.path, s.attributes))
        }
        FO_RENAME => rename(job, &sources(job)?),
        _ if job.flags & FOF_MULTIDESTFILES != 0 => {
            let sources = sources(job)?;
            if sources.len() != job.to.len() {
                return Err(DE_INVALIDFILES);
            }
            sources.iter().zip(&job.to).try_for_each(|(s, to)| place(job, s, destination(Some(to))?.0))
        }
        _ => transfer_all(job),
    }
}

/// SHFILEOPSTRUCT, for both kinds of strings.
#[repr(C)]
pub struct FileOperation<C> {
    owner: usize,
    function: u32,
    from: *const C,
    to: *const C,
    flags: u16,
    aborted: i32,
    name_mappings: usize,
    title: *const C,
}
const _: () = assert!(size_of::<FileOperation<u16>>() == 56);

/// The strings of a list that an empty one ends.
///
/// # Safety
/// `p` is null or such a list; `read` reads one string (without its NUL) and
/// gives its length.
unsafe fn strings<C>(mut p: *const C, read: impl Fn(*const C) -> Vec<u16>) -> Vec<Vec<u16>> {
    let mut all = Vec::new();
    while !p.is_null() {
        let s = read(p);
        if s.is_empty() {
            break;
        }
        // SAFETY: the next string is after this one's NUL; both code units
        // and ANSI bytes come one for one.
        p = unsafe { p.add(s.len() + 1) };
        all.push(s);
    }
    all
}

/// SHFileOperation for either kind of strings.
///
/// # Safety
/// `op` is null or as SHFileOperation wants it.
unsafe fn operate<C>(op: *mut FileOperation<C>, read: impl Fn(*const C) -> Vec<u16>) -> i32 {
    // SAFETY: the caller's structure and lists.
    unsafe {
        if op.is_null() || (*op).from.is_null() {
            return ERROR_INVALID_PARAMETER as i32;
        }
        (*op).aborted = 0;
        (*op).name_mappings = 0;
        if !matches!((*op).function, FO_MOVE..=FO_RENAME) {
            return ERROR_INVALID_PARAMETER as i32;
        }
        let job = Job { owner: (*op).owner, function: (*op).function, from: strings((*op).from, &read), to: strings((*op).to, &read), flags: (*op).flags };
        let result = run(&job);
        (*op).aborted = i32::from(result == Err(ERROR_CANCELLED));
        set_error(0);
        result.err().unwrap_or(0) as i32
    }
}

/// SHFileOperationW.
///
/// # Safety
/// `op` is null or a SHFILEOPSTRUCTW whose lists end with an empty string.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHFileOperationW(op: *mut FileOperation<u16>) -> i32 {
    // SAFETY: the caller's word.
    unsafe { operate(op, |p| wide(p).to_vec()) }
}

/// SHFileOperationA.
///
/// # Safety
/// `op` is null or a SHFILEOPSTRUCTA whose lists end with an empty string.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHFileOperationA(op: *mut FileOperation<u8>) -> i32 {
    // SAFETY: the caller's word.
    unsafe { operate(op, |p| from_ansi(narrow(p))) }
}

/// SHFreeNameMappings: this DLL gives none.
#[unsafe(no_mangle)]
pub extern "system" fn SHFreeNameMappings(_mappings: usize) {}
