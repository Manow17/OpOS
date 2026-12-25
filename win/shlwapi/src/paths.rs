//! The Path functions that only look at a path or change it where it
//! stands.
//!
//! What a function writes stays below MAX_PATH units; where it would not,
//! the function fails and leaves the path (PathAppend and PathCombine leave
//! an empty one), as on Windows 11.

use crate::parts::*;
use crate::shape;
use crate::unit::{MAX_PATH, Unit, both};
use alloc::vec::Vec;
use opos_rtl::nls;
use opos_shelltext::utf16;

const S_OK: i32 = 0;
const S_FALSE: i32 = 1;

/// PMSF_MULTIPLE: a list of patterns.
const PMSF_MULTIPLE: u32 = 0x1;
/// PMSF_DONT_STRIP_SPACES: a pattern's leading spaces count.
const PMSF_DONT_STRIP_SPACES: u32 = 0x1_0000;

const GCT_LFNCHAR: u32 = 0x1;
const GCT_SHORTCHAR: u32 = 0x2;
const GCT_WILD: u32 = 0x4;
const GCT_SEPARATOR: u32 = 0x8;

both! {
    PathAddBackslashA PathAddBackslashW = add_backslash(path: *mut C) -> *mut C;
    PathAddExtensionA PathAddExtensionW = add_extension(path: *mut C, extension: *const C) -> i32;
    PathAppendA PathAppendW = append(path: *mut C, more: *const C) -> i32;
    PathBuildRootA PathBuildRootW = build_root(root: *mut C, drive: i32) -> *mut C;
    PathCanonicalizeA PathCanonicalizeW = canonicalize(to: *mut C, path: *const C) -> i32;
    PathCombineA PathCombineW = combine(to: *mut C, path: *const C, more: *const C) -> *mut C;
    PathCommonPrefixA PathCommonPrefixW = common_prefix(a: *const C, b: *const C, to: *mut C) -> i32;
    PathCompactPathExA PathCompactPathExW = compact(to: *mut C, path: *const C, size: u32, flags: u32) -> i32;
    PathFindExtensionA PathFindExtensionW = find_extension(path: *const C) -> *const C;
    PathFindFileNameA PathFindFileNameW = find_file_name(path: *const C) -> *const C;
    PathFindNextComponentA PathFindNextComponentW = find_next_component(path: *const C) -> *const C;
    PathGetArgsA PathGetArgsW = get_args(path: *const C) -> *const C;
    PathGetCharTypeA PathGetCharTypeW = char_type(c: C) -> u32;
    PathGetDriveNumberA PathGetDriveNumberW = drive_number(path: *const C) -> i32;
    PathIsFileSpecA PathIsFileSpecW = is_file_spec(path: *const C) -> i32;
    PathIsLFNFileSpecA PathIsLFNFileSpecW = is_lfn(path: *const C) -> i32;
    PathIsNetworkPathA PathIsNetworkPathW = is_unc_path(path: *const C) -> i32;
    PathIsPrefixA PathIsPrefixW = is_prefix(prefix: *const C, path: *const C) -> i32;
    PathIsRelativeA PathIsRelativeW = is_relative_path(path: *const C) -> i32;
    PathIsRootA PathIsRootW = is_root_path(path: *const C) -> i32;
    PathIsSameRootA PathIsSameRootW = is_same_root(a: *const C, b: *const C) -> i32;
    PathIsUNCA PathIsUNCW = is_unc_path(path: *const C) -> i32;
    PathIsUNCServerA PathIsUNCServerW = is_server(path: *const C) -> i32;
    PathIsUNCServerShareA PathIsUNCServerShareW = is_share(path: *const C) -> i32;
    PathIsURLA PathIsURLW = is_url(path: *const C) -> i32;
    PathMakePrettyA PathMakePrettyW = make_pretty(path: *mut C) -> i32;
    PathMatchSpecA PathMatchSpecW = match_spec(name: *const C, spec: *const C) -> i32;
    PathMatchSpecExA PathMatchSpecExW = match_spec_ex(name: *const C, spec: *const C, flags: u32) -> i32;
    PathParseIconLocationA PathParseIconLocationW = parse_icon_location(path: *mut C) -> i32;
    PathQuoteSpacesA PathQuoteSpacesW = quote_spaces(path: *mut C) -> i32;
    PathRelativePathToA PathRelativePathToW = relative_path_to(to: *mut C, from: *const C, from_attributes: u32, target: *const C, target_attributes: u32) -> i32;
    PathRemoveArgsA PathRemoveArgsW = remove_args(path: *mut C);
    PathRemoveBackslashA PathRemoveBackslashW = remove_backslash(path: *mut C) -> *mut C;
    PathRemoveBlanksA PathRemoveBlanksW = remove_blanks(path: *mut C);
    PathRemoveExtensionA PathRemoveExtensionW = remove_extension(path: *mut C);
    PathRemoveFileSpecA PathRemoveFileSpecW = remove_file_spec(path: *mut C) -> i32;
    PathRenameExtensionA PathRenameExtensionW = rename_extension(path: *mut C, extension: *const C) -> i32;
    PathSkipRootA PathSkipRootW = path_after_root(path: *const C) -> *const C;
    PathStripPathA PathStripPathW = strip_path(path: *mut C);
    PathStripToRootA PathStripToRootW = strip_to_root(path: *mut C) -> i32;
    PathUndecorateA PathUndecorateW = undecorate(path: *mut C);
    PathUnquoteSpacesA PathUnquoteSpacesW = unquote_spaces(path: *mut C) -> i32;
}

/// Changes a path where it stands: writes what `change` makes of it, if it
/// makes something. Whether it did.
///
/// # Safety
/// `path` is null or a NUL-terminated string in a buffer that takes the
/// answer.
unsafe fn edit<C: Unit>(path: *mut C, change: impl FnOnce(&[u16]) -> Option<Vec<u16>>) -> i32 {
    if path.is_null() {
        return 0;
    }
    // SAFETY: the caller's word.
    unsafe {
        let Some(new) = change(&C::text(path)) else { return 0 };
        C::put(path, &new);
    }
    1
}

/// Whether `ask` says yes to a path.
///
/// # Safety
/// `path` is null or NUL-terminated.
unsafe fn is<C: Unit>(path: *const C, ask: impl FnOnce(&[u16]) -> bool) -> i32 {
    // SAFETY: the caller's word.
    i32::from(!path.is_null() && ask(&unsafe { C::text(path) }))
}

/// A place in a path, null if `find` finds none.
///
/// # Safety
/// `path` is null or NUL-terminated.
unsafe fn place<C: Unit>(path: *const C, find: impl FnOnce(&[u16]) -> Option<usize>) -> *const C {
    if path.is_null() {
        return path;
    }
    // SAFETY: the caller's word; the place is inside the string.
    unsafe { find(&C::text(path)).map_or(core::ptr::null(), |i| path.add(i)) }
}

/// A new path if it fits in MAX_PATH.
fn short(path: Vec<u16>) -> Option<Vec<u16>> {
    (path.len() < MAX_PATH).then_some(path)
}

/// The end of the path with a `\` there; null if it would be too long.
unsafe fn add_backslash<C: Unit>(path: *mut C) -> *mut C {
    // SAFETY: the caller's word: a buffer of MAX_PATH units.
    unsafe {
        if edit(path, |s| short(shape::with_backslash(s))) == 0 {
            return core::ptr::null_mut();
        }
        path.add(C::text(path).len())
    }
}

/// Null adds `.exe`. A path with an extension stays.
unsafe fn add_extension<C: Unit>(path: *mut C, new: *const C) -> i32 {
    // SAFETY: the caller's word: a buffer of MAX_PATH units.
    unsafe {
        let new = if new.is_null() { utf16(".exe") } else { C::text(new) };
        edit(path, |s| if extension(s) == s.len() { short([s, &new[..]].concat()) } else { None })
    }
}

/// Writes a path, or an empty one for None. Whether there was one.
///
/// # Safety
/// `to` is null or takes MAX_PATH units.
unsafe fn answer<C: Unit>(to: *mut C, path: Option<Vec<u16>>) -> i32 {
    if to.is_null() {
        return 0;
    }
    // SAFETY: the caller's word; the path is shorter.
    unsafe { C::put(to, path.as_deref().unwrap_or(&[])) };
    i32::from(path.is_some())
}

unsafe fn append<C: Unit>(path: *mut C, more: *const C) -> i32 {
    if path.is_null() || more.is_null() {
        return 0;
    }
    // SAFETY: the caller's word: a buffer of MAX_PATH units.
    unsafe { answer(path, shape::appended(&C::text(path), &C::text(more))) }
}

unsafe fn build_root<C: Unit>(root: *mut C, drive: i32) -> *mut C {
    if !root.is_null() {
        let letter = u8::try_from(drive).ok().filter(|&d| d < 26).map(|d| u16::from(b'A' + d));
        // SAFETY: the caller's word: a buffer of four units.
        unsafe { C::put(root, letter.map(|l| [l, COLON, BACKSLASH]).as_ref().map_or(&[][..], |s| &s[..])) };
    }
    root
}

unsafe fn canonicalize<C: Unit>(to: *mut C, path: *const C) -> i32 {
    // SAFETY: the caller's word: a buffer of MAX_PATH units.
    unsafe { answer(to, if path.is_null() { None } else { shape::canonical(&C::text(path)) }) }
}

/// Null for either path is an empty one; null for both fails.
unsafe fn combine<C: Unit>(to: *mut C, path: *const C, more: *const C) -> *mut C {
    // SAFETY: the caller's word: a buffer of MAX_PATH units.
    let done = unsafe {
        let both_null = path.is_null() && more.is_null();
        answer(to, if both_null { None } else { shape::combined(&C::text(path), &C::text(more)) })
    };
    if done == 0 { core::ptr::null_mut() } else { to }
}

unsafe fn common_prefix<C: Unit>(a: *const C, b: *const C, to: *mut C) -> i32 {
    // SAFETY: the caller's word: `to` is null or takes MAX_PATH units.
    unsafe {
        let (a, b) = (C::text(a), C::text(b));
        let n = shape::common(&a, &b);
        answer(to, Some(a[..n.min(a.len()).min(MAX_PATH - 1)].to_vec()));
        n as i32
    }
}

unsafe fn compact<C: Unit>(to: *mut C, path: *const C, size: u32, _flags: u32) -> i32 {
    if to.is_null() || path.is_null() || size == 0 {
        return 0;
    }
    // SAFETY: the caller's word: `to` takes `size` units.
    unsafe { C::put(to, &shape::compact(&C::text(path), size as usize)) };
    1
}

unsafe fn find_extension<C: Unit>(path: *const C) -> *const C {
    // SAFETY: the caller's string.
    unsafe { place(path, |s| Some(extension(s))) }
}

unsafe fn find_file_name<C: Unit>(path: *const C) -> *const C {
    // SAFETY: the caller's string.
    unsafe { place(path, |s| Some(file_name(s))) }
}

unsafe fn find_next_component<C: Unit>(path: *const C) -> *const C {
    // SAFETY: the caller's string.
    unsafe { place(path, next_component) }
}

unsafe fn get_args<C: Unit>(path: *const C) -> *const C {
    // SAFETY: the caller's string.
    unsafe { place(path, |s| Some(arguments(s))) }
}

unsafe fn path_after_root<C: Unit>(path: *const C) -> *const C {
    // SAFETY: the caller's string.
    unsafe { place(path, skip_root) }
}

/// What a character may be in a name. `/` and the control characters are
/// nothing.
unsafe fn char_type<C: Unit>(c: C) -> u32 {
    let c = c.wide();
    match u8::try_from(c) {
        Ok(0..=0x1F | b'"' | b'/' | b'<' | b'>' | b'|') => 0,
        Ok(b' ' | b',' | b';') => GCT_LFNCHAR,
        Ok(b'*' | b'?') => GCT_WILD,
        Ok(b':' | b'\\') => GCT_SEPARATOR,
        _ => GCT_LFNCHAR | GCT_SHORTCHAR,
    }
}

/// 0 for A, -1 for a path without a drive.
unsafe fn drive_number<C: Unit>(path: *const C) -> i32 {
    // SAFETY: the caller's string.
    let s = unsafe { C::text(path) };
    drive_at(&s).map_or(-1, |at| i32::from(nls::upper(s[at])) - i32::from(b'A'))
}

unsafe fn is_file_spec<C: Unit>(path: *const C) -> i32 {
    // SAFETY: the caller's string.
    unsafe { is(path, |s| !s.contains(&BACKSLASH) && !s.contains(&COLON)) }
}

unsafe fn is_lfn<C: Unit>(path: *const C) -> i32 {
    // SAFETY: the caller's string.
    unsafe { is(path, is_long_name) }
}

unsafe fn is_unc_path<C: Unit>(path: *const C) -> i32 {
    // SAFETY: the caller's string.
    unsafe { is(path, is_unc) }
}

unsafe fn is_prefix<C: Unit>(prefix: *const C, path: *const C) -> i32 {
    // SAFETY: the caller's strings.
    unsafe {
        let path = C::text(path);
        is(prefix, |s| shape::common(s, &path) == s.len())
    }
}

unsafe fn is_relative_path<C: Unit>(path: *const C) -> i32 {
    // SAFETY: the caller's string. Null is a relative path on Windows, too.
    i32::from(is_relative(&unsafe { C::text(path) }))
}

unsafe fn is_root_path<C: Unit>(path: *const C) -> i32 {
    // SAFETY: the caller's string.
    unsafe { is(path, is_root) }
}

unsafe fn is_same_root<C: Unit>(a: *const C, b: *const C) -> i32 {
    // SAFETY: the caller's strings.
    unsafe {
        let b = C::text(b);
        is(a, |a| skip_root(a).is_some_and(|root| shape::common(a, &b) + 1 >= root))
    }
}

unsafe fn is_server<C: Unit>(path: *const C) -> i32 {
    // SAFETY: the caller's string.
    unsafe { is(path, |s| is_unc(s) && unc_depth(s) == 0) }
}

unsafe fn is_share<C: Unit>(path: *const C) -> i32 {
    // SAFETY: the caller's string.
    unsafe { is(path, |s| is_unc(s) && unc_depth(s) == 1) }
}

unsafe fn is_url<C: Unit>(path: *const C) -> i32 {
    // SAFETY: the caller's string.
    unsafe { is(path, |s| scheme(s).is_some()) }
}

/// Lowers all but the first letter, unless an ASCII letter is low already.
unsafe fn make_pretty<C: Unit>(path: *mut C) -> i32 {
    let low = |&c: &u16| u8::try_from(c).is_ok_and(|c| c.is_ascii_lowercase());
    let lowered = |s: &[u16]| s.iter().enumerate().map(|(i, &c)| if i == 0 { c } else { nls::lower(c) }).collect();
    // SAFETY: the caller's string, which keeps its length.
    unsafe { edit(path, |s| if s.iter().any(low) { None } else { Some(lowered(s)) }) }
}

/// Whether a name fits a pattern, or one of a list of them.
fn matches(name: &[u16], spec: &[u16], flags: u32) -> bool {
    let fits = |pattern| shape::fits(name, if flags & PMSF_DONT_STRIP_SPACES == 0 { shape::without_lead(pattern) } else { pattern });
    if flags & PMSF_MULTIPLE == 0 { fits(spec) } else { spec.is_empty() || shape::patterns(spec).any(fits) }
}

unsafe fn match_spec<C: Unit>(name: *const C, spec: *const C) -> i32 {
    if name.is_null() || spec.is_null() {
        return 0;
    }
    // SAFETY: the caller's strings.
    let (name, spec) = unsafe { (C::text(name), C::text(spec)) };
    i32::from(matches(&name, &spec, PMSF_MULTIPLE))
}

/// S_OK if the name fits, S_FALSE if not.
unsafe fn match_spec_ex<C: Unit>(name: *const C, spec: *const C, flags: u32) -> i32 {
    // SAFETY: the caller's strings.
    let (name, spec) = unsafe { (C::text(name), C::text(spec)) };
    if matches(&name, &spec, flags) { S_OK } else { S_FALSE }
}

/// Takes `,number` off `file,number`, then the quotes around the file and
/// then the spaces (quotes with spaces around them stay); the number, 0
/// without one.
unsafe fn parse_icon_location<C: Unit>(path: *mut C) -> i32 {
    let mut icon = 0;
    let split = |s: &[u16]| {
        let comma = s.iter().rposition(|&c| c == u16::from(b','));
        let number = comma.map(|i| &s[i + 1..]).filter(|n| starts_number(n));
        if let Some(number) = number {
            icon = crate::number::leading(number) as i32;
        }
        let file = if number.is_some() { &s[..comma.unwrap_or(s.len())] } else { s };
        Some(trimmed(unquoted(file).unwrap_or(file)).to_vec())
    };
    // SAFETY: the caller's string, which only gets shorter.
    unsafe { edit(path, split) };
    icon
}

/// Whether a digit follows any spaces and `-` at the start.
fn starts_number(s: &[u16]) -> bool {
    let first = s.iter().find(|&&c| c != SPACE && c != u16::from(b'-'));
    first.is_some_and(|&c| crate::number::digit(c).is_some())
}

/// Without the spaces around it.
fn trimmed(s: &[u16]) -> &[u16] {
    let s = shape::without_lead(s);
    &s[..s.len() - s.iter().rev().take_while(|&&c| c == SPACE).count()]
}

/// What stands between quotes at both ends; one quote alone is both.
fn unquoted(s: &[u16]) -> Option<&[u16]> {
    match s {
        [QUOTE] => Some(&[]),
        [QUOTE, inside @ .., QUOTE] => Some(inside),
        _ => None,
    }
}

/// Quotes around a path with spaces.
unsafe fn quote_spaces<C: Unit>(path: *mut C) -> i32 {
    // SAFETY: the caller's word: a buffer of MAX_PATH units.
    unsafe { edit(path, |s| if s.contains(&SPACE) { short([&[QUOTE][..], s, &[QUOTE]].concat()) } else { None }) }
}

unsafe fn relative_path_to<C: Unit>(to: *mut C, from: *const C, from_attributes: u32, target: *const C, _target_attributes: u32) -> i32 {
    const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x10;
    // SAFETY: the caller's strings, and a buffer of MAX_PATH units.
    unsafe {
        let mut from = C::text(from);
        if from_attributes & FILE_ATTRIBUTE_DIRECTORY == 0 {
            from.truncate(shape::folder_end(&from));
        }
        answer(to, shape::relative_to(&from, &C::text(target)).and_then(short))
    }
}

unsafe fn remove_args<C: Unit>(path: *mut C) {
    let program = |s: &[u16]| {
        let s = &s[..arguments(s)];
        Some(s[..s.len() - s.iter().rev().take_while(|&&c| c == SPACE).count()].to_vec())
    };
    // SAFETY: the caller's string, which only gets shorter.
    unsafe { edit(path, program) };
}

/// Takes a `\` off the end, but not a root's. Where the `\` was, or the
/// path's last character.
unsafe fn remove_backslash<C: Unit>(path: *mut C) -> *mut C {
    if path.is_null() {
        return path;
    }
    // SAFETY: the caller's string, which only gets shorter.
    unsafe {
        let s = C::text(path);
        let last = s.len().saturating_sub(1);
        if s.last() == Some(&BACKSLASH) && !is_root(&s) {
            C::put(path, &s[..last]);
        }
        path.add(last)
    }
}

unsafe fn remove_blanks<C: Unit>(path: *mut C) {
    // SAFETY: the caller's string, which only gets shorter.
    unsafe { edit(path, |s| Some(trimmed(s).to_vec())) };
}

unsafe fn remove_extension<C: Unit>(path: *mut C) {
    // SAFETY: the caller's string, which only gets shorter.
    unsafe { edit(path, |s| Some(s[..extension(s)].to_vec())) };
}

/// Whether something went.
unsafe fn remove_file_spec<C: Unit>(path: *mut C) -> i32 {
    let folder = |s: &[u16]| Some(shape::folder_end(s)).filter(|&end| end != s.len()).map(|end| s[..end].to_vec());
    // SAFETY: the caller's string, which only gets shorter.
    unsafe { edit(path, folder) }
}

unsafe fn rename_extension<C: Unit>(path: *mut C, new: *const C) -> i32 {
    if new.is_null() {
        return 0;
    }
    // SAFETY: the caller's word: a buffer of MAX_PATH units.
    unsafe {
        let new = C::text(new);
        edit(path, |s| short([&s[..extension(s)], &new[..]].concat()))
    }
}

unsafe fn strip_path<C: Unit>(path: *mut C) {
    // SAFETY: the caller's string, which only gets shorter.
    unsafe { edit(path, |s| Some(s[file_name(s)..].to_vec())) };
}

/// A path without a root becomes empty.
unsafe fn strip_to_root<C: Unit>(path: *mut C) -> i32 {
    if path.is_null() {
        return 0;
    }
    // SAFETY: the caller's string, which only gets shorter.
    unsafe { answer(path, shape::root(&C::text(path))) }
}

unsafe fn undecorate<C: Unit>(path: *mut C) {
    // SAFETY: the caller's string, which only gets shorter.
    unsafe { edit(path, shape::undecorated) };
}

unsafe fn unquote_spaces<C: Unit>(path: *mut C) -> i32 {
    // SAFETY: the caller's string, which only gets shorter.
    unsafe { edit(path, |s| unquoted(s).map(<[u16]>::to_vec)) }
}
