//! GetOpenFileName and GetSaveFileName (ANSI and Unicode), and
//! GetFileTitle.
//!
//! The dialog is OpOS's own: a "Look in" box of drives and the current
//! folder's path (cmb2), an Up button, the folder's list (lst1, folders
//! first, then the files the type filter lets through), the file name
//! (edt1), the type filter (cmb1), "Open as read-only" (chx1), Open or
//! Save (IDOK), Cancel and Help (pshHelp), with the control ids of
//! Windows's dialogs (dlgs.h), so that hooks and programs that drive the
//! dialog by them work. It runs on user32's dialog manager.
//!
//! What was measured on Windows 11 with a probe and then
//! win/tests/c/cdlgfile.c. Windows's own dialog can be driven on the host
//! without changing its settings only in its old style (a hook without
//! OFN_EXPLORER): the Explorer and Vista styles show a shell view, which
//! remembers folders in the registry ("shell bags") and the files chosen
//! in its lists of recent files. So the results are compared with the
//! old style; where the documentation says the newer styles differ, OpOS
//! follows the documentation for them (`legacy` below):
//!
//! * Errors before the dialog shows, in this order: lStructSize neither
//!   sizeof(OPENFILENAME) (152) nor OPENFILENAME_SIZE_VERSION_400 (136):
//!   CDERR_STRUCTSIZE; nMaxFile 0 (lpstrFile NULL too):
//!   CDERR_INITIALIZATION; OFN_ENABLEHOOK without a hook: CDERR_NOHOOK;
//!   OFN_ENABLETEMPLATEHANDLE with hInstance NULL: CDERR_LOCKRESFAILURE;
//!   OFN_ENABLETEMPLATE whose template is not found:
//!   CDERR_FINDRESFAILURE; a starting lpstrFile with a character no file
//!   name may hold: FNERR_INVALIDFILENAME (nothing else changed).
//!   lpstrFile NULL with a size is allowed (nothing is written to it).
//! * What is typed (OK, or Enter in the name box): `/` is `\`; a name
//!   with `*` or `?` becomes the list's pattern (its folder part is gone
//!   to first); a folder is gone into; `..` goes up; otherwise it is the
//!   file, relative to the folder shown, kept as typed (spaces and a
//!   trailing dot too). `"`, `<`, `>`, `|` and control characters: a
//!   message "The file name is not valid".
//! * The default extension (lpstrDefExt, all of it, after a dot) is
//!   added to a name whose extension is empty (`a.` too) unless a file of
//!   that name exists as typed (`noext`). OFN_EXTENSIONDIFFERENT is set
//!   when lpstrDefExt is given and the extension differs from it (case
//!   ignored; a lpstrDefExt longer than three characters always
//!   differs).
//! * Then, in order: OFN_PATHMUSTEXIST (OFN_FILEMUSTEXIST sets it in
//!   Flags at once, and OFN_CREATEPROMPT both) and a folder that is not
//!   there; OFN_FILEMUSTEXIST and a file that is not there; OFN_CREATEPROMPT
//!   and a file that is not there (Yes or No, instead of the last); in a Save dialog, OFN_NOREADONLYRETURN and a
//!   read-only file; OFN_OVERWRITEPROMPT and a file that is there ("Confirm
//!   Save As", Yes or No). Each is a message box over the dialog, which
//!   stays open; its caption is the dialog's (Windows 11 shows them as
//!   task dialogs: the captions and buttons are compared, not the texts).
//! * The results are written before the hook is asked (FILEOKSTRING, or
//!   CDN_FILEOK in the Explorer style), and stay written if it refuses
//!   the name: lpstrFile the full path, nFileOffset where the name starts
//!   in it, nFileExtension where the extension starts (after the dot; the
//!   end of the string when there is none), lpstrFileTitle the name (cut
//!   to fit), nFilterIndex the filter shown (0 for the custom filter),
//!   Flags with OFN_READONLY as chx1 is checked. A path that does not fit
//!   nMaxFile: the size it needs (characters with the NUL) in the first
//!   WORD, and the call fails with FNERR_BUFFERTOOSMALL after the hook
//!   (the ANSI calls set nFileOffset and nFileExtension to 0 then).
//!   With no filters at all nFilterIndex becomes 0x10000.
//! * lpstrCustomFilter gets the pattern the list shows each time it
//!   changes (from the start). nFilterIndex 0 or past the last filter is
//!   the custom filter.
//! * The process's current directory becomes the folder shown when the
//!   dialog ends (OK or Cancel), unless OFN_NOCHANGEDIR.
//! * The old style's peculiarities, kept only in that style: `a.` with a
//!   default extension becomes `a..txt` and without one nFileExtension is
//!   the end of the string (documented for the other styles: no extension
//!   is added and nFileExtension is 0); a file title cut to fit leaves
//!   nFileExtension 0; the starting folder is lpstrInitialDir even when
//!   lpstrFile names another (the other styles go to lpstrFile's folder).
//!
//! * Several files (OFN_ALLOWMULTISELECT): the list takes an extended
//!   selection, whose files go into the name box (the old style:
//!   separated by spaces; the Explorer style: in quotes when there are
//!   several). What is typed is split the same way; one name is taken as
//!   above. Several are written as `write_multi` says: measured in the old
//!   style (the folder with its backslash, a space before each name, one
//!   NUL; no title, nFileExtension 0, OFN_READONLY not reported; names
//!   kept as typed, `sub\c.txt` and repeats too; OFN_FILEMUSTEXIST checks
//!   each), the Explorer style's as documented (the folder, each name
//!   after a NUL, two NULs). One file is a whole path, with one NUL in the
//!   old style and two in the Explorer style. Windows's old style gives
//!   names with spaces in their short (8.3) form; OpOS's disks have no
//!   short names, so such a name is returned as it is.
//!
//! Not built: the old style's own templates
//! (OFN_ENABLETEMPLATE without OFN_EXPLORER: OpOS's dialog is used), the
//! places bar, sizing, shortcuts, network paths, share violations.

use crate::sys::*;
use crate::tpl::{self, Tpl};
use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

// OPENFILENAME's flags.
pub const OFN_READONLY: u32 = 0x1;
pub const OFN_OVERWRITEPROMPT: u32 = 0x2;
pub const OFN_HIDEREADONLY: u32 = 0x4;
pub const OFN_NOCHANGEDIR: u32 = 0x8;
pub const OFN_SHOWHELP: u32 = 0x10;
pub const OFN_ENABLEHOOK: u32 = 0x20;
pub const OFN_ENABLETEMPLATE: u32 = 0x40;
pub const OFN_ENABLETEMPLATEHANDLE: u32 = 0x80;
pub const OFN_NOVALIDATE: u32 = 0x100;
pub const OFN_ALLOWMULTISELECT: u32 = 0x200;
pub const OFN_EXTENSIONDIFFERENT: u32 = 0x400;
pub const OFN_PATHMUSTEXIST: u32 = 0x800;
pub const OFN_FILEMUSTEXIST: u32 = 0x1000;
pub const OFN_CREATEPROMPT: u32 = 0x2000;
pub const OFN_NOREADONLYRETURN: u32 = 0x8000;
pub const OFN_EXPLORER: u32 = 0x8_0000;
pub const OFN_FORCESHOWHIDDEN: u32 = 0x1000_0000;

// Errors.
pub const CDERR_STRUCTSIZE: u32 = 0x1;
pub const CDERR_INITIALIZATION: u32 = 0x2;
pub const CDERR_FINDRESFAILURE: u32 = 0x6;
pub const CDERR_LOADRESFAILURE: u32 = 0x7;
pub const CDERR_LOCKRESFAILURE: u32 = 0x8;
pub const CDERR_NOHOOK: u32 = 0xB;
pub const CDERR_DIALOGFAILURE: u32 = 0xFFFF;
pub const FNERR_INVALIDFILENAME: u32 = 0x3002;
pub const FNERR_BUFFERTOOSMALL: u32 = 0x3003;

// Control ids (dlgs.h).
pub const CHX1: i32 = 0x410;
pub const LST1: i32 = 0x460;
pub const CMB1: i32 = 0x470;
pub const CMB2: i32 = 0x471;
pub const CMB13: i32 = 0x47C;
pub const EDT1: i32 = 0x480;
pub const STC2: i32 = 0x441;
pub const STC3: i32 = 0x442;
pub const STC4: i32 = 0x443;
pub const PSH_HELP: i32 = 0x40E;
/// The Up button (the id of the Explorer style's toolbar).
pub const CTL1: i32 = 0x4A0;

// The Explorer style's notifications and messages.
const CDN_INITDONE: u32 = (-601i32) as u32;
const CDN_SELCHANGE: u32 = (-602i32) as u32;
const CDN_FOLDERCHANGE: u32 = (-603i32) as u32;
const CDN_HELP: u32 = (-605i32) as u32;
const CDN_FILEOK: u32 = (-606i32) as u32;
const CDN_TYPECHANGE: u32 = (-607i32) as u32;
const CDM_FIRST: u32 = WM_USER + 100;
const CDM_GETSPEC: u32 = CDM_FIRST;
const CDM_GETFILEPATH: u32 = CDM_FIRST + 1;
const CDM_GETFOLDERPATH: u32 = CDM_FIRST + 2;
const CDM_GETFOLDERIDLIST: u32 = CDM_FIRST + 3;
const CDM_SETCONTROLTEXT: u32 = CDM_FIRST + 4;
const CDM_HIDECONTROL: u32 = CDM_FIRST + 5;
const CDM_SETDEFEXT: u32 = CDM_FIRST + 6;

/// The old style's selection-change codes (LBSELCHSTRING's high word).
const CD_LBSELCHANGE: u32 = 0;

const RT_DIALOG: usize = 5;

/// OPENFILENAME (A and W have the same layout; strings in the caller's
/// kind). The last three fields are there only when lStructSize is
/// sizeof(OPENFILENAME).
#[repr(C)]
pub struct Ofn {
    pub size: u32,
    pub owner: usize,
    pub instance: usize,
    pub filter: usize,
    pub custom_filter: usize,
    pub max_cust_filter: u32,
    pub filter_index: u32,
    pub file: usize,
    pub max_file: u32,
    pub file_title: usize,
    pub max_file_title: u32,
    pub initial_dir: usize,
    pub title: usize,
    pub flags: u32,
    pub file_offset: u16,
    pub file_extension: u16,
    pub def_ext: usize,
    pub cust_data: isize,
    pub hook: usize,
    pub template_name: usize,
}

const SIZE_FULL: u32 = 152;
const SIZE_400: u32 = 136;

const BS: u16 = b'\\' as u16;
const DOT: u16 = b'.' as u16;
const COLON: u16 = b':' as u16;

/// One line of the folder's list.
struct Entry {
    name: Vec<u16>,
    dir: bool,
    size: u64,
}

/// One line of the "Look in" box: a drive or a folder of the path shown.
struct Place {
    path: Vec<u16>,
    name: Vec<u16>,
    level: u32,
    drive: bool,
}

/// A dialog's state, from WM_INITDIALOG to its end (DWLP_USER).
struct Dlg {
    ofn: *mut Ofn,
    ansi: bool,
    save: bool,
    legacy: bool,
    /// OFN_ALLOWMULTISELECT: the list takes several files.
    multi: bool,
    /// How many files the list had selected (the old style's LBSELCHSTRING
    /// tells whether one was added or taken away).
    selected: usize,
    flags: u32,
    hook: Option<DlgProc>,
    /// The Explorer style's hook dialog (a child of this one).
    child: usize,
    /// The child's template (Explorer style with OFN_ENABLETEMPLATE*).
    child_tpl: usize,
    /// The folder shown: a full path, `X:\` for a drive's root.
    folder: Vec<u16>,
    /// (description, patterns) of the filters; the custom filter first
    /// when there is one.
    filters: Vec<(Vec<u16>, Vec<u16>)>,
    has_custom: bool,
    /// The patterns the list shows (`;` between them).
    pattern: Vec<u16>,
    entries: Vec<Entry>,
    places: Vec<Place>,
    def_ext: Option<Vec<u16>>,
    start_dir: Vec<u16>,
    fileok: u32,
    lbselch: u32,
    help: u32,
    /// Brushes and pens for the owner-drawn lists.
    font: usize,
}

fn lower(c: u16) -> u16 {
    if (u16::from(b'A')..=u16::from(b'Z')).contains(&c) { c + 32 } else { c }
}

fn eq_ci(a: &[u16], b: &[u16]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| lower(*x) == lower(*y))
}

fn cmp_ci(a: &[u16], b: &[u16]) -> core::cmp::Ordering {
    a.iter().map(|c| lower(*c)).cmp(b.iter().map(|c| lower(*c)))
}

/// DOS-style wildcard matching (case ignored): `*` any run, `?` one
/// character; `*.*` matches every name, `*.` names without a dot.
pub fn matches(name: &[u16], pattern: &[u16]) -> bool {
    let star = u16::from(b'*');
    let q = u16::from(b'?');
    if pattern == [star, DOT, star] {
        return true;
    }
    if pattern == [star, DOT] {
        return !name.contains(&DOT);
    }
    let (n, p): (Vec<u16>, Vec<u16>) = (name.iter().map(|c| lower(*c)).collect(), pattern.iter().map(|c| lower(*c)).collect());
    let (mut i, mut j) = (0, 0);
    let (mut star_at, mut mark) = (None, 0);
    while i < n.len() {
        if j < p.len() && (p[j] == q || p[j] == n[i]) {
            i += 1;
            j += 1;
        } else if j < p.len() && p[j] == star {
            star_at = Some(j);
            mark = i;
            j += 1;
        } else if let Some(s) = star_at {
            j = s + 1;
            mark += 1;
            i = mark;
        } else {
            return false;
        }
    }
    while j < p.len() && p[j] == star {
        j += 1;
    }
    j == p.len()
}

/// The patterns of a filter string (`*.txt;*.log`), trimmed.
fn patterns(p: &[u16]) -> Vec<Vec<u16>> {
    p.split(|c| *c == u16::from(b';'))
        .map(|s| {
            let a = s.iter().position(|c| *c != 32).unwrap_or(s.len());
            let b = s.iter().rposition(|c| *c != 32).map_or(a, |x| x + 1);
            s[a..b].to_vec()
        })
        .filter(|s| !s.is_empty())
        .collect()
}

fn has_wildcard(s: &[u16]) -> bool {
    s.iter().any(|c| *c == u16::from(b'*') || *c == u16::from(b'?'))
}

/// Whether `s` has a character no file name may hold (wildcards aside).
fn invalid(s: &[u16]) -> bool {
    s.iter().enumerate().any(|(i, &c)| c < 32 || [b'"', b'<', b'>', b'|'].iter().any(|b| c == u16::from(*b)) || (c == COLON && i != 1))
}

/// `dir` and `name` joined by one backslash.
fn join(dir: &[u16], name: &[u16]) -> Vec<u16> {
    let mut p = dir.to_vec();
    if p.last() != Some(&BS) {
        p.push(BS);
    }
    p.extend_from_slice(name);
    p
}

/// The folder above `dir` (None at a drive's root).
fn parent(dir: &[u16]) -> Option<Vec<u16>> {
    if dir.len() <= 3 {
        return None;
    }
    let i = dir.iter().rposition(|c| *c == BS)?;
    Some(if i <= 2 { dir[..3].to_vec() } else { dir[..i].to_vec() })
}

/// Where the name starts in a path.
fn name_start(p: &[u16]) -> usize {
    p.iter().rposition(|c| *c == BS || *c == COLON).map_or(0, |i| i + 1)
}

/// What was typed, made into a full path from the folder shown: the
/// root (a drive's `X:\`, or the folder's drive for `\...`), then each
/// component, `.` dropped and `..` going up (not past the root); the last
/// component is kept as typed. Returns the path and whether it ended with
/// a backslash.
fn resolve(folder: &[u16], typed: &[u16]) -> (Vec<u16>, bool) {
    let t: Vec<u16> = typed.iter().map(|c| if *c == u16::from(b'/') { BS } else { *c }).collect();
    let (root, rest): (Vec<u16>, Vec<u16>) = if t.len() >= 2 && t[0] == BS && t[1] == BS {
        // A UNC path: kept as it is.
        return (t.clone(), t.last() == Some(&BS));
    } else if t.len() >= 2 && t[1] == COLON {
        let drive = lower(t[0]);
        if t.len() >= 3 && t[2] == BS {
            (vec![t[0], COLON, BS], t[3..].to_vec())
        } else if folder.len() >= 2 && lower(folder[0]) == drive {
            (folder.to_vec(), t[2..].to_vec())
        } else {
            (vec![t[0], COLON, BS], t[2..].to_vec())
        }
    } else if t.first() == Some(&BS) {
        (folder[..3.min(folder.len())].to_vec(), t[1..].to_vec())
    } else {
        (folder.to_vec(), t.clone())
    };
    let trailing = rest.last() == Some(&BS);
    // The root's own components (it may be the folder shown).
    let mut parts: Vec<Vec<u16>> = root[3.min(root.len())..].split(|c| *c == BS).filter(|s| !s.is_empty()).map(|s| s.to_vec()).collect();
    for c in rest.split(|c| *c == BS) {
        if c.is_empty() || c == [DOT] {
            continue;
        }
        if c == [DOT, DOT] {
            parts.pop();
            continue;
        }
        parts.push(c.to_vec());
    }
    let mut p = root[..3.min(root.len())].to_vec();
    for (i, c) in parts.iter().enumerate() {
        if i > 0 {
            p.push(BS);
        }
        p.extend_from_slice(c);
    }
    (p, trailing)
}

fn attributes(p: &[u16]) -> u32 {
    let z = z(p);
    // SAFETY: a NUL-terminated path.
    unsafe { GetFileAttributesW(z.as_ptr()) }
}

fn is_dir(p: &[u16]) -> bool {
    let a = attributes(p);
    a != INVALID_FILE_ATTRIBUTES && a & FILE_ATTRIBUTE_DIRECTORY != 0
}

fn exists(p: &[u16]) -> bool {
    attributes(p) != INVALID_FILE_ATTRIBUTES
}

fn current_dir() -> Vec<u16> {
    let mut b = [0u16; 512];
    // SAFETY: a plain call into the buffer.
    let n = unsafe { GetCurrentDirectoryW(b.len() as u32, b.as_mut_ptr()) } as usize;
    let mut v = b[..n.min(b.len())].to_vec();
    if v.len() > 3 && v.last() == Some(&BS) {
        v.pop();
    }
    v
}

fn set_current_dir(p: &[u16]) {
    let z = z(p);
    // SAFETY: a NUL-terminated path.
    unsafe { SetCurrentDirectoryW(z.as_ptr()) };
}

/// The folder's entries: folders, then the files that match one of the
/// patterns, each by name (case ignored); hidden and system ones only
/// with `hidden`.
fn list(folder: &[u16], pats: &[Vec<u16>], hidden: bool) -> Vec<Entry> {
    let mut dirs = Vec::new();
    let mut files = Vec::new();
    let spec = z(&join(folder, &[u16::from(b'*')]));
    let mut fd = FindData::ZERO;
    // SAFETY: a NUL-terminated pattern and an out buffer.
    let h = unsafe { FindFirstFileW(spec.as_ptr(), &mut fd) };
    if h != INVALID_HANDLE_VALUE {
        loop {
            let name = fd.name().to_vec();
            let skip = name == [DOT] || name == [DOT, DOT] || (!hidden && fd.attributes & (FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM) != 0);
            if !skip {
                if fd.attributes & FILE_ATTRIBUTE_DIRECTORY != 0 {
                    dirs.push(Entry { name, dir: true, size: 0 });
                } else if pats.is_empty() || pats.iter().any(|p| matches(&name, p)) {
                    files.push(Entry { name, dir: false, size: fd.size() });
                }
            }
            // SAFETY: the search handle and buffer.
            if unsafe { FindNextFileW(h, &mut fd) } == 0 {
                break;
            }
        }
        // SAFETY: the search handle.
        unsafe { FindClose(h) };
    }
    dirs.sort_by(|a, b| cmp_ci(&a.name, &b.name));
    files.sort_by(|a, b| cmp_ci(&a.name, &b.name));
    dirs.extend(files);
    dirs
}

/// The drives and, under the folder's own drive, each folder of its
/// path.
fn places(folder: &[u16]) -> Vec<Place> {
    // SAFETY: a plain call.
    let mask = unsafe { GetLogicalDrives() };
    let mut v = Vec::new();
    let here = folder.first().map(|c| lower(*c));
    for i in 0..26u16 {
        let letter = u16::from(b'A') + i;
        let on = mask & (1 << i) != 0 || here == Some(lower(letter));
        if !on {
            continue;
        }
        let root = vec![letter, COLON, BS];
        v.push(Place { path: root.clone(), name: vec![letter, COLON], level: 0, drive: true });
        if here == Some(lower(letter)) && folder.len() > 3 {
            let mut path = folder[..3].to_vec();
            for (k, c) in folder[3..].split(|c| *c == BS).filter(|s| !s.is_empty()).enumerate() {
                if path.len() > 3 {
                    path.push(BS);
                }
                path.extend_from_slice(c);
                v.push(Place { path: path.clone(), name: c.to_vec(), level: k as u32 + 1, drive: false });
            }
        }
    }
    v
}

/// A file's size as the list shows it: kilobytes, rounded up, with
/// thousands separated by commas.
fn size_text(n: u64) -> Vec<u16> {
    let kb = n.div_ceil(1024);
    let digits = format!("{kb}");
    let mut s = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            s.push(',');
        }
        s.push(c);
    }
    s.push_str(" KB");
    s.encode_utf16().collect()
}

// ------------------------------------------------------------------ the call

/// GetOpenFileName / GetSaveFileName, either kind.
fn run(ofn: *mut Ofn, save: bool, ansi: bool) -> i32 {
    crate::set_error(0);
    if ofn.is_null() {
        crate::set_error(CDERR_INITIALIZATION);
        return 0;
    }
    // SAFETY: the caller's structure, of the size it says.
    let o = unsafe { &mut *ofn };
    if o.size != SIZE_FULL && o.size != SIZE_400 {
        crate::set_error(CDERR_STRUCTSIZE);
        return 0;
    }
    if o.max_file == 0 {
        crate::set_error(CDERR_INITIALIZATION);
        return 0;
    }
    if o.flags & OFN_ENABLEHOOK != 0 && o.hook == 0 {
        crate::set_error(CDERR_NOHOOK);
        return 0;
    }
    let legacy = o.flags & (OFN_ENABLEHOOK | OFN_ENABLETEMPLATE | OFN_ENABLETEMPLATEHANDLE) != 0 && o.flags & OFN_EXPLORER == 0;
    let mut child_tpl = 0;
    if o.flags & OFN_ENABLETEMPLATEHANDLE != 0 {
        child_tpl = o.instance;
        if child_tpl == 0 {
            crate::set_error(CDERR_LOCKRESFAILURE);
            return 0;
        }
    } else if o.flags & OFN_ENABLETEMPLATE != 0 {
        // SAFETY: plain resource calls.
        let r = unsafe { FindResourceW(o.instance, o.template_name, RT_DIALOG) };
        if r == 0 || o.template_name == 0 {
            crate::set_error(CDERR_FINDRESFAILURE);
            return 0;
        }
        // SAFETY: as above.
        let data = unsafe { LoadResource(o.instance, r) };
        // SAFETY: as above.
        let p = unsafe { LockResource(data) };
        if p.is_null() {
            crate::set_error(CDERR_LOADRESFAILURE);
            return 0;
        }
        child_tpl = p as usize;
    }
    let start = if o.file != 0 { text_at(o.file, ansi) } else { Vec::new() };
    if o.flags & OFN_NOVALIDATE == 0 && invalid(&start) {
        crate::set_error(FNERR_INVALIDFILENAME);
        return 0;
    }
    if o.flags & OFN_CREATEPROMPT != 0 {
        o.flags |= OFN_FILEMUSTEXIST;
    }
    if o.flags & OFN_FILEMUSTEXIST != 0 {
        o.flags |= OFN_PATHMUSTEXIST;
    }

    // The filters: the custom one first (when it has a description).
    let mut filters: Vec<(Vec<u16>, Vec<u16>)> = Vec::new();
    let custom = multi_at(o.custom_filter, ansi);
    let has_custom = o.custom_filter != 0 && !custom.is_empty();
    if has_custom {
        filters.push((custom[0].clone(), custom.get(1).cloned().unwrap_or_default()));
    }
    let given = multi_at(o.filter, ansi);
    for pair in given.chunks(2) {
        filters.push((pair[0].clone(), pair.get(1).cloned().unwrap_or_default()));
    }

    let mut d = Box::new(Dlg {
        ofn,
        ansi,
        save,
        legacy,
        multi: o.flags & OFN_ALLOWMULTISELECT != 0,
        selected: 0,
        flags: o.flags,
        hook: if o.flags & OFN_ENABLEHOOK != 0 {
            // SAFETY: the caller's hook procedure (LPOFNHOOKPROC has the
            // dialog procedure's signature).
            Some(unsafe { core::mem::transmute::<usize, DlgProc>(o.hook) })
        } else {
            None
        },
        child: 0,
        child_tpl,
        folder: Vec::new(),
        filters,
        has_custom,
        pattern: Vec::new(),
        entries: Vec::new(),
        places: Vec::new(),
        def_ext: if o.def_ext != 0 { Some(text_at(o.def_ext, ansi)) } else { None },
        start_dir: current_dir(),
        fileok: register("commdlg_FileNameOK"),
        lbselch: register("commdlg_LBSelChangedNotify"),
        help: register("commdlg_help"),
        font: 0,
    });

    let caption = if o.title != 0 {
        text_at(o.title, ansi)
    } else if save {
        "Save As".encode_utf16().collect()
    } else {
        "Open".encode_utf16().collect()
    };
    let t = template(&caption, save, o.flags);
    let owner = o.owner;
    let dp: *mut Dlg = &mut *d;
    // SAFETY: an in-memory template; the state outlives the dialog.
    let r = unsafe { DialogBoxIndirectParamW(crate::module(), t.as_ptr() as *const u8, owner, proc_, dp as isize) };
    if r == -1 {
        crate::set_error(CDERR_DIALOGFAILURE);
        return 0;
    }
    i32::from(r == 1)
}

fn register(name: &str) -> u32 {
    let w = wz(name);
    // SAFETY: a NUL-terminated name.
    unsafe { RegisterWindowMessageW(w.as_ptr()) }
}

/// The dialog's template (dialog units).
fn template(caption: &[u16], save: bool, flags: u32) -> Vec<u32> {
    let extra = flags & OFN_HIDEREADONLY == 0 && !save || flags & OFN_SHOWHELP != 0;
    let h: i16 = if extra { 208 } else { 192 };
    let mut t = Tpl::new(
        tpl::WS_POPUP | tpl::WS_CAPTION | tpl::WS_SYSMENU | tpl::WS_CLIPCHILDREN | tpl::DS_MODALFRAME | tpl::DS_3DLOOK | tpl::DS_SETFONT,
        0,
        300,
        h,
        caption,
    );
    let tab = tpl::WS_VISIBLE | tpl::WS_TABSTOP;
    let w = |s: &str| -> Vec<u16> { s.encode_utf16().collect() };
    t.item(tpl::STATIC, STC4 as u16, &w("Look &in:"), tpl::WS_VISIBLE | tpl::SS_LEFTNOWORDWRAP, 0, 7, 9, 36, 9);
    t.item(
        tpl::COMBOBOX,
        CMB2 as u16,
        &[],
        tab | tpl::WS_VSCROLL | tpl::CBS_DROPDOWNLIST | tpl::CBS_OWNERDRAWFIXED | tpl::CBS_HASSTRINGS,
        0,
        45,
        7,
        198,
        160,
    );
    t.item(tpl::BUTTON, CTL1 as u16, &w("&Up"), tab | tpl::BS_PUSHBUTTON, 0, 249, 6, 44, 14);
    t.item(
        tpl::LISTBOX,
        LST1 as u16,
        &[],
        tab | tpl::WS_VSCROLL
            | tpl::WS_BORDER
            | tpl::LBS_NOTIFY
            | tpl::LBS_OWNERDRAWFIXED
            | tpl::LBS_HASSTRINGS
            | tpl::LBS_NOINTEGRALHEIGHT
            | if flags & OFN_ALLOWMULTISELECT != 0 { tpl::LBS_EXTENDEDSEL } else { 0 },
        0,
        7,
        26,
        286,
        122,
    );
    let row = 156i16;
    t.item(tpl::STATIC, STC3 as u16, &w("File &name:"), tpl::WS_VISIBLE | tpl::SS_LEFTNOWORDWRAP, 0, 7, row + 2, 52, 9);
    t.item(tpl::EDIT, EDT1 as u16, &[], tab | tpl::WS_BORDER | tpl::ES_AUTOHSCROLL, 0, 62, row, 178, 13);
    t.item(tpl::STATIC, STC2 as u16, &w("Files of &type:"), tpl::WS_VISIBLE | tpl::SS_LEFTNOWORDWRAP, 0, 7, row + 20, 52, 9);
    t.item(tpl::COMBOBOX, CMB1 as u16, &[], tab | tpl::WS_VSCROLL | tpl::CBS_DROPDOWNLIST | tpl::CBS_HASSTRINGS, 0, 62, row + 18, 178, 100);
    let ro = flags & OFN_HIDEREADONLY == 0 && !save;
    t.item(
        tpl::BUTTON,
        CHX1 as u16,
        &w("Open as &read-only"),
        if ro { tab } else { tpl::WS_TABSTOP } | tpl::BS_AUTOCHECKBOX,
        0,
        62,
        row + 36,
        120,
        10,
    );
    t.item(tpl::BUTTON, IDOK as u16, &w(if save { "&Save" } else { "&Open" }), tab | tpl::WS_GROUP | tpl::BS_DEFPUSHBUTTON, 0, 246, row - 1, 47, 15);
    t.item(tpl::BUTTON, IDCANCEL as u16, &w("Cancel"), tab | tpl::BS_PUSHBUTTON, 0, 246, row + 17, 47, 15);
    t.item(
        tpl::BUTTON,
        PSH_HELP as u16,
        &w("&Help"),
        if flags & OFN_SHOWHELP != 0 { tab } else { tpl::WS_TABSTOP } | tpl::BS_PUSHBUTTON,
        0,
        246,
        row + 35,
        47,
        15,
    );
    t.finish()
}

/// The state of dialog `h`.
fn state(h: usize) -> Option<&'static mut Dlg> {
    // SAFETY: DWLP_USER holds the state's address from WM_INITDIALOG to
    // the dialog's end (the state outlives it).
    let p = unsafe { GetWindowLongPtrW(h, DWLP_USER) } as *mut Dlg;
    if p.is_null() { None } else { Some(unsafe { &mut *p }) }
}

/// The old style's hook: asked first about every message.
fn call_hook(d: &Dlg, h: usize, msg: u32, wp: usize, lp: isize) -> isize {
    match d.hook {
        // SAFETY: the caller's hook procedure.
        Some(f) => unsafe { f(h, msg, wp, lp) },
        None => 0,
    }
}

/// An Explorer-style notification to the hook's dialog; its answer.
fn notify(h: usize, code: u32) -> isize {
    let Some(d) = state(h) else { return 0 };
    if d.child == 0 {
        return 0;
    }
    let (child, ofn) = (d.child, d.ofn as usize);
    let mut n = OfNotify { hdr: Nmhdr { from: h, id: 0, code }, ofn, file: 0 };
    // SAFETY: a notification to the hook's dialog, as Windows sends it.
    unsafe { SendMessageW(child, WM_NOTIFY, 0, &mut n as *mut OfNotify as isize) }
}

unsafe extern "system" fn proc_(h: usize, msg: u32, wp: usize, lp: isize) -> isize {
    if msg == WM_INITDIALOG {
        // SAFETY: the state given to DialogBoxIndirectParam.
        unsafe { SetWindowLongPtrW(h, DWLP_USER, lp) };
        init(h);
        let Some(d) = state(h) else { return 1 };
        if d.legacy && d.hook.is_some() {
            let ofn = d.ofn as isize;
            call_hook(d, h, WM_INITDIALOG, 0, ofn);
        }
        return 0;
    }
    let Some(d) = state(h) else { return 0 };
    if d.legacy && d.hook.is_some() && msg != WM_DRAWITEM && msg != WM_MEASUREITEM {
        let r = call_hook(d, h, msg, wp, lp);
        if r != 0 {
            return r;
        }
    }
    match msg {
        WM_MEASUREITEM => {
            let m = lp as *mut MeasureItem;
            // SAFETY: the list's MEASUREITEMSTRUCT.
            unsafe { (*m).height = 20 };
            1
        }
        WM_DRAWITEM => {
            // SAFETY: the list's DRAWITEMSTRUCT.
            draw_item(h, unsafe { &*(lp as *const DrawItem) });
            1
        }
        WM_COMMAND => {
            command(h, (wp & 0xFFFF) as i32, (wp >> 16) as u32 & 0xFFFF);
            1
        }
        WM_CLOSE => {
            finish(h, 0);
            1
        }
        m if (CDM_FIRST..=CDM_SETDEFEXT).contains(&m) => {
            let r = cdm(h, m, wp, lp);
            // SAFETY: a dialog's answer.
            unsafe { SetWindowLongPtrW(h, DWLP_MSGRESULT, r) };
            1
        }
        _ => 0,
    }
}

/// WM_INITDIALOG: the filters, the starting folder and name, the hook's
/// dialog.
fn init(h: usize) {
    let Some(d) = state(h) else { return };
    // SAFETY: the caller's structure.
    let o = unsafe { &mut *d.ofn };
    // SAFETY: a plain call.
    d.font = unsafe { SendMessageW(h, WM_GETFONT, 0, 0) } as usize;

    // The type filter.
    for (desc, _) in &d.filters {
        let s = z(desc);
        // SAFETY: a NUL-terminated string.
        unsafe { SendDlgItemMessageW(h, CMB1, CB_ADDSTRING, 0, s.as_ptr() as isize) };
    }
    let index = o.filter_index as usize;
    let sel = if d.has_custom {
        if index == 0 || index >= d.filters.len() { 0 } else { index }
    } else if index == 0 || index > d.filters.len() {
        0
    } else {
        index - 1
    };
    if !d.filters.is_empty() {
        // SAFETY: a plain call.
        unsafe { SendDlgItemMessageW(h, CMB1, CB_SETCURSEL, sel, 0) };
        let p = d.filters[sel].1.clone();
        set_pattern(d, p);
    }

    // The starting folder and name.
    let start = if o.file != 0 { text_at(o.file, d.ansi) } else { Vec::new() };
    let initial = if o.initial_dir != 0 { text_at(o.initial_dir, d.ansi) } else { Vec::new() };
    let here = current_dir();
    let mut folder = here.clone();
    if !initial.is_empty() {
        let (p, _) = resolve(&here, &initial);
        if is_dir(&p) {
            folder = p;
        }
    }
    let mut name = start.clone();
    if has_wildcard(&start) {
        let i = name_start(&start);
        set_pattern(d, start[i..].to_vec());
    } else if !d.legacy && !start.is_empty() {
        // The newer styles start in the folder lpstrFile names.
        let i = name_start(&start);
        if i > 0 {
            let (p, _) = resolve(&folder, &start[..i]);
            if is_dir(&p) {
                folder = p;
                name = start[i..].to_vec();
            }
        }
    }
    d.folder = folder;
    let nz = z(&name);
    // SAFETY: NUL-terminated text.
    unsafe {
        SendDlgItemMessageW(h, EDT1, EM_LIMITTEXT, 1024, 0);
        SetDlgItemTextW(h, EDT1, nz.as_ptr());
    }
    if d.flags & OFN_READONLY != 0 {
        // SAFETY: a plain call.
        unsafe { CheckDlgButton(h, CHX1, 1) };
    }
    if d.flags & OFN_HIDEREADONLY != 0 || d.save {
        // SAFETY: plain calls.
        unsafe { ShowWindow(GetDlgItem(h, CHX1), SW_HIDE) };
    }
    if d.flags & OFN_SHOWHELP == 0 {
        // SAFETY: plain calls.
        unsafe { ShowWindow(GetDlgItem(h, PSH_HELP), SW_HIDE) };
    }
    refresh(h);

    // The Explorer style's hook dialog, below the dialog's own controls.
    if !d.legacy && (d.hook.is_some() || d.child_tpl != 0) {
        let empty = Tpl::new(tpl::WS_CHILD | tpl::WS_VISIBLE | tpl::WS_CLIPSIBLINGS | tpl::DS_CONTROL | tpl::DS_3DLOOK, 0, 0, 0, &[]).finish();
        let tp = if d.child_tpl != 0 { d.child_tpl as *const u8 } else { empty.as_ptr() as *const u8 };
        let inst = if d.child_tpl != 0 && d.flags & OFN_ENABLETEMPLATE != 0 { o.instance } else { crate::module() };
        let proc_child: DlgProc = d.hook.unwrap_or(child_default);
        let ofn = d.ofn as isize;
        // SAFETY: the caller's template and hook, as Windows uses them.
        let child = unsafe { CreateDialogIndirectParamW(inst, tp, h, proc_child, ofn) };
        let Some(d) = state(h) else { return };
        d.child = child;
        if child != 0 {
            let mut cr = Rect::default();
            let mut kr = Rect::default();
            let mut wr = Rect::default();
            // SAFETY: plain calls on our windows.
            unsafe {
                GetClientRect(h, &mut cr);
                GetClientRect(child, &mut kr);
                GetWindowRect(h, &mut wr);
                SetWindowPos(child, 0, 0, cr.bottom, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
                let grow_w = (kr.right - cr.right).max(0);
                SetWindowPos(h, 0, 0, 0, wr.right - wr.left + grow_w, wr.bottom - wr.top + kr.bottom, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
                ShowWindow(child, SW_SHOW);
            }
        }
        notify(h, CDN_INITDONE);
        notify(h, CDN_FOLDERCHANGE);
    }
    // The focus in the name box, its text selected.
    // SAFETY: plain calls.
    unsafe {
        let e = GetDlgItem(h, EDT1);
        SetFocus(e);
        SendMessageW(e, EM_SETSEL, 0, -1);
    }
}

unsafe extern "system" fn child_default(_h: usize, _m: u32, _wp: usize, _lp: isize) -> isize {
    0
}

/// Fills the list and the "Look in" box for the folder shown.
fn refresh(h: usize) {
    let Some(d) = state(h) else { return };
    let pats = patterns(&d.pattern);
    d.entries = list(&d.folder, &pats, d.flags & OFN_FORCESHOWHIDDEN != 0);
    d.places = places(&d.folder);
    // SAFETY: plain calls filling our own controls (no notifications come
    // back for these messages).
    unsafe {
        let l = GetDlgItem(h, LST1);
        SendMessageW(l, LB_RESETCONTENT, 0, 0);
        for (i, e) in d.entries.iter().enumerate() {
            let s = z(&e.name);
            let at = SendMessageW(l, LB_ADDSTRING, 0, s.as_ptr() as isize);
            SendMessageW(l, LB_SETITEMDATA, at as usize, i as isize);
        }
        let c = GetDlgItem(h, CMB2);
        SendMessageW(c, CB_RESETCONTENT, 0, 0);
        let mut sel = 0;
        for (i, p) in d.places.iter().enumerate() {
            let s = z(&p.name);
            SendMessageW(c, CB_ADDSTRING, 0, s.as_ptr() as isize);
            SendMessageW(c, CB_SETITEMDATA, i, i as isize);
            if eq_ci(&p.path, &d.folder) {
                sel = i;
            }
        }
        SendMessageW(c, CB_SETCURSEL, sel, 0);
    }
}

/// Sets the pattern the list shows; the custom filter (when there is
/// one) gets it at once, as on Windows.
fn set_pattern(d: &mut Dlg, pat: Vec<u16>) {
    d.pattern = pat;
    // SAFETY: the caller's structure.
    let o = unsafe { &mut *d.ofn };
    if d.has_custom && o.max_cust_filter > 0 {
        let custom = multi_at(o.custom_filter, d.ansi);
        let mut v = custom[0].clone();
        v.push(0);
        v.extend_from_slice(&d.pattern);
        let max = o.max_cust_filter as usize;
        let fits = if d.ansi { to_ansi(&v).len() + 2 <= max } else { v.len() + 2 <= max };
        if fits {
            put(o.custom_filter, &v, max, d.ansi, true);
        }
    }
}

/// Goes to folder `p` (a full path that is a folder).
fn go(h: usize, p: Vec<u16>) {
    let Some(d) = state(h) else { return };
    d.folder = p;
    refresh(h);
    notify(h, CDN_FOLDERCHANGE);
}

fn command(h: usize, id: i32, code: u32) {
    match (id, code) {
        (IDOK, BN_CLICKED) => ok(h),
        (IDCANCEL, BN_CLICKED) => finish(h, 0),
        (CTL1, BN_CLICKED) => {
            if let Some(p) = state(h).and_then(|d| parent(&d.folder)) {
                go(h, p);
            }
        }
        (PSH_HELP, BN_CLICKED) => {
            let Some(d) = state(h) else { return };
            // SAFETY: the caller's structure.
            let owner = unsafe { (*d.ofn).owner };
            let (msg, ofn, child) = (d.help, d.ofn as isize, d.child);
            if child != 0 {
                notify(h, CDN_HELP);
            } else if owner != 0 {
                // SAFETY: HELPMSGSTRING to the owner, as Windows sends it.
                unsafe { SendMessageW(owner, msg, h, ofn) };
            }
        }
        (LST1, LBN_SELCHANGE) => {
            let Some(d) = state(h) else { return };
            if d.multi {
                multi_selchange(h);
                return;
            }
            // SAFETY: plain calls.
            let sel = unsafe { SendDlgItemMessageW(h, LST1, LB_GETCURSEL, 0, 0) };
            if sel < 0 {
                return;
            }
            // SAFETY: as above.
            let i = unsafe { SendDlgItemMessageW(h, LST1, LB_GETITEMDATA, sel as usize, 0) } as usize;
            let Some(e) = d.entries.get(i) else { return };
            if !e.dir {
                let s = z(&e.name);
                // SAFETY: NUL-terminated text.
                unsafe { SetDlgItemTextW(h, EDT1, s.as_ptr()) };
            }
            let (legacy, lbselch, ofn_hook) = (d.legacy, d.lbselch, d.hook.is_some());
            if legacy && ofn_hook {
                if let Some(d) = state(h) {
                    call_hook(d, h, lbselch, LST1 as usize, (sel as isize & 0xFFFF) | ((CD_LBSELCHANGE as isize) << 16));
                }
            } else {
                notify(h, CDN_SELCHANGE);
            }
        }
        (LST1, LBN_DBLCLK) => {
            let Some(d) = state(h) else { return };
            // SAFETY: plain calls.
            let sel = unsafe { SendDlgItemMessageW(h, LST1, LB_GETCURSEL, 0, 0) };
            if sel < 0 {
                return;
            }
            // SAFETY: as above.
            let i = unsafe { SendDlgItemMessageW(h, LST1, LB_GETITEMDATA, sel as usize, 0) } as usize;
            let Some(e) = d.entries.get(i) else { return };
            if e.dir {
                let p = join(&d.folder, &e.name);
                go(h, p);
            } else {
                ok(h);
            }
        }
        (CMB2, CBN_SELCHANGE) => {
            let Some(d) = state(h) else { return };
            // SAFETY: a plain call.
            let sel = unsafe { SendDlgItemMessageW(h, CMB2, CB_GETCURSEL, 0, 0) };
            if let Some(p) = d.places.get(sel.max(0) as usize) {
                let path = p.path.clone();
                if is_dir(&path) {
                    go(h, path);
                } else {
                    refresh(h);
                }
            }
        }
        (CMB1, CBN_SELCHANGE) => {
            let Some(d) = state(h) else { return };
            // SAFETY: a plain call.
            let sel = unsafe { SendDlgItemMessageW(h, CMB1, CB_GETCURSEL, 0, 0) };
            if let Some(f) = d.filters.get(sel.max(0) as usize) {
                let p = f.1.clone();
                set_pattern(d, p);
            }
            refresh(h);
            let (legacy, lbselch, ofn_hook) = (d.legacy, d.lbselch, d.hook.is_some());
            if legacy && ofn_hook {
                if let Some(d) = state(h) {
                    call_hook(d, h, lbselch, CMB1 as usize, (sel as isize & 0xFFFF) | ((CD_LBSELCHANGE as isize) << 16));
                }
            } else {
                notify(h, CDN_TYPECHANGE);
            }
        }
        _ => {}
    }
}

/// A message box over the dialog.
fn message(h: usize, text: &str, caption: Option<&str>, style: u32) -> i32 {
    let t = wz(text);
    let c = match caption {
        Some(c) => wz(c),
        None => z(&window_text(h)),
    };
    // SAFETY: NUL-terminated strings; the box's loop may send messages to
    // the dialog (no state is held across it).
    unsafe { MessageBoxW(h, t.as_ptr(), c.as_ptr(), style) }
}

fn lossy(w: &[u16]) -> String {
    String::from_utf16_lossy(w)
}

/// The filter index the caller sees: 0 for the custom filter, else from
/// 1; 0x10000 when there are no filters at all (measured).
fn filter_index(d: &Dlg, h: usize) -> u32 {
    // SAFETY: a plain call.
    let sel = unsafe { SendDlgItemMessageW(h, CMB1, CB_GETCURSEL, 0, 0) };
    if d.filters.is_empty() {
        return 0x1_0000;
    }
    if sel < 0 {
        return 0;
    }
    if d.has_custom { sel as u32 } else { sel as u32 + 1 }
}

/// OK: what the name box says, as the module's notes describe.
fn ok(h: usize) {
    // A folder chosen in the list, with the list focused or the name box
    // empty: go into it.
    let typed = item_text(h, EDT1);
    {
        let Some(d) = state(h) else { return };
        // SAFETY: plain calls.
        let (focus, list) = unsafe { (GetFocus(), GetDlgItem(h, LST1)) };
        // SAFETY: as above (in a list of several, the caret's item, if it
        // is selected).
        let sel = unsafe {
            let c = SendDlgItemMessageW(h, LST1, LB_GETCURSEL, 0, 0);
            if d.multi && c >= 0 && SendDlgItemMessageW(h, LST1, LB_GETSEL, c as usize, 0) <= 0 { -1 } else { c }
        };
        if sel >= 0 && (focus == list || typed.is_empty()) {
            // SAFETY: as above.
            let i = unsafe { SendDlgItemMessageW(h, LST1, LB_GETITEMDATA, sel as usize, 0) } as usize;
            if let Some(e) = d.entries.get(i).filter(|e| e.dir) {
                let p = join(&d.folder, &e.name);
                go(h, p);
                return;
            }
        }
    }
    if typed.is_empty() {
        return;
    }
    let Some(d) = state(h) else { return };
    let mut typed = typed;
    if d.multi {
        let names = split_names(&typed, d.legacy);
        if names.len() > 1 {
            multi_ok(h, names);
            return;
        }
        if let Some(one) = names.into_iter().next() {
            typed = one;
        }
    }
    let flags = d.flags;
    let legacy = d.legacy;
    if flags & OFN_NOVALIDATE == 0 && invalid(&typed) {
        let n = lossy(&typed);
        message(h, &format!("{n}\nThe file name is not valid."), None, MB_OK | MB_ICONEXCLAMATION);
        return;
    }
    let folder = d.folder.clone();
    // A pattern: show what it matches (in its folder).
    if has_wildcard(&typed) {
        let i = name_start(&typed);
        let pat = typed[i..].to_vec();
        if i > 0 {
            let (dir, _) = resolve(&folder, &typed[..i]);
            if !is_dir(&dir) {
                message(h, &format!("{}\nPath does not exist.\nCheck the path and try again.", lossy(&typed)), None, MB_OK | MB_ICONEXCLAMATION);
                return;
            }
            d.folder = dir;
        }
        set_pattern(d, pat.clone());
        refresh(h);
        let s = z(&pat);
        // SAFETY: NUL-terminated text.
        unsafe { SetDlgItemTextW(h, EDT1, s.as_ptr()) };
        notify(h, CDN_FOLDERCHANGE);
        return;
    }
    let (mut path, trailing) = resolve(&folder, &typed);
    if trailing || is_dir(&path) {
        if is_dir(&path) {
            go(h, path);
            // SAFETY: an empty string.
            unsafe { SetDlgItemTextW(h, EDT1, [0u16].as_ptr()) };
        } else {
            message(h, &format!("{}\nPath does not exist.\nCheck the path and try again.", lossy(&typed)), None, MB_OK | MB_ICONEXCLAMATION);
        }
        return;
    }
    // The default extension.
    let start = name_start(&path);
    let def_ext = d.def_ext.clone();
    let name = path[start..].to_vec();
    let dot = name.iter().rposition(|c| *c == DOT);
    let ext_empty = dot.is_none_or(|i| i + 1 == name.len());
    let trailing_dot = dot.is_some_and(|i| i + 1 == name.len());
    if let Some(de) = def_ext.as_ref().filter(|e| !e.is_empty()) {
        if ext_empty && !(trailing_dot && !legacy) && !exists(&path) {
            path.push(DOT);
            path.extend_from_slice(de);
        }
    }
    // The checks, in Windows's order.
    let dir_of = if start <= 3 { &path[..start] } else { &path[..start - 1] };
    let shown = lossy(&path[start..]);
    if flags & OFN_PATHMUSTEXIST != 0 && !is_dir(dir_of) {
        message(h, &format!("{shown}\nPath does not exist.\nCheck the path and try again."), None, MB_OK | MB_ICONEXCLAMATION);
        return;
    }
    let attrs = attributes(&path);
    let there = attrs != INVALID_FILE_ATTRIBUTES;
    if flags & OFN_FILEMUSTEXIST != 0 && flags & OFN_CREATEPROMPT == 0 && !there {
        message(h, &format!("{shown}\nFile not found.\nCheck the file name and try again."), None, MB_OK | MB_ICONEXCLAMATION);
        return;
    }
    if flags & OFN_CREATEPROMPT != 0 && !there && message(h, &format!("{shown} does not exist.\nDo you want to create it?"), None, MB_YESNO | MB_ICONEXCLAMATION) != IDYES {
        return;
    }
    if let Some(d) = state(h) {
        if d.save && there && attrs & FILE_ATTRIBUTE_READONLY != 0 && flags & OFN_NOREADONLYRETURN != 0 {
            message(h, &format!("{shown}\nThis file is set to read-only.\nTry again with a different file name."), None, MB_OK | MB_ICONEXCLAMATION);
            return;
        }
        if d.save
            && there
            && flags & OFN_OVERWRITEPROMPT != 0
            && message(h, &format!("{shown} already exists.\nDo you want to replace it?"), Some("Confirm Save As"), MB_YESNO | MB_ICONEXCLAMATION) != IDYES
        {
            return;
        }
    }
    // The results, then the hook.
    let Some(d) = state(h) else { return };
    let too_small = write_results(d, h, &path);
    let refused = if d.legacy {
        if d.hook.is_some() {
            let (msg, ofn) = (d.fileok, d.ofn as isize);
            call_hook(d, h, msg, 0, ofn) != 0
        } else {
            false
        }
    } else {
        notify(h, CDN_FILEOK) != 0
    };
    if refused {
        return;
    }
    if too_small {
        crate::set_error(FNERR_BUFFERTOOSMALL);
        finish(h, 2);
        return;
    }
    finish(h, 1);
}

/// Writes lpstrFile, the offsets, the title, the filter index and the
/// flags for `path`; whether lpstrFile was too small.
fn write_results(d: &mut Dlg, h: usize, path: &[u16]) -> bool {
    let ansi = d.ansi;
    // SAFETY: the caller's structure.
    let o = unsafe { &mut *d.ofn };
    let start = name_start(path);
    let name = &path[start..];
    let dot = name.iter().rposition(|c| *c == DOT);
    let mut ext = match dot {
        Some(i) if i + 1 == name.len() && !d.legacy => 0,
        Some(i) => start + i + 1,
        None => path.len(),
    };
    // In bytes for the ANSI calls (the same for the single-byte code page).
    let (start_u, len_u) = if ansi { (to_ansi(&path[..start]).len(), to_ansi(path).len()) } else { (start, path.len()) };
    if ansi && ext != 0 {
        ext = to_ansi(&path[..ext.min(path.len())]).len();
    }
    o.file_offset = start_u as u16;
    o.file_extension = ext as u16;
    let mut flags = o.flags & !(OFN_READONLY | OFN_EXTENSIONDIFFERENT);
    // SAFETY: a plain call.
    if unsafe { IsDlgButtonChecked(h, CHX1) } != 0 {
        flags |= OFN_READONLY;
    }
    if let Some(de) = d.def_ext.as_ref() {
        let e = match dot {
            Some(i) => &name[i + 1..],
            None => &[][..],
        };
        if !eq_ci(e, de) || de.len() > 3 {
            flags |= OFN_EXTENSIONDIFFERENT;
        }
    }
    o.flags = flags;
    d.flags = flags;
    o.filter_index = filter_index(d, h);
    // The title.
    if o.file_title != 0 && o.max_file_title > 0 {
        let max = o.max_file_title as usize;
        let cut = if ansi { to_ansi(name).len() + 1 > max } else { name.len() + 1 > max };
        put(o.file_title, name, max, ansi, false);
        if cut && d.legacy {
            o.file_extension = 0;
        }
    }
    // The path.
    // In a dialog of several files one file is still a whole path, ended
    // by two NULs in the Explorer style and by one in the old (measured).
    let multi = o.flags & OFN_ALLOWMULTISELECT != 0 && !d.legacy;
    let need = len_u + 1 + usize::from(multi);
    if o.file == 0 {
        return false;
    }
    if need > o.max_file as usize {
        if ansi {
            // The ANSI calls leave no offsets then (measured).
            o.file_offset = 0;
            o.file_extension = 0;
        }
        let n = (len_u + 1) as u16;
        // SAFETY: the caller's buffer holds at least one character (two
        // bytes for the ANSI calls, as Windows assumes).
        unsafe { (o.file as *mut u8).cast::<[u8; 2]>().write_unaligned(n.to_le_bytes()) };
        return true;
    }
    put(o.file, path, o.max_file as usize, ansi, multi);
    false
}

/// The names typed in a dialog of several files: the old style's are
/// separated by spaces; the Explorer style's are in quotes (`"a.txt"
/// "b.txt"`), and text with no quote is one name, spaces and all.
fn split_names(t: &[u16], legacy: bool) -> Vec<Vec<u16>> {
    let q = u16::from(b'"');
    if legacy {
        return t.split(|c| *c == 32).filter(|s| !s.is_empty()).map(|s| s.to_vec()).collect();
    }
    if !t.contains(&q) {
        return vec![t.to_vec()];
    }
    t.split(|c| *c == q).enumerate().filter(|(i, s)| i % 2 == 1 && !s.is_empty()).map(|(_, s)| s.to_vec()).collect()
}

/// The list's selection changed in a dialog of several files: the name
/// box gets the selected files (the old style: separated by spaces; the
/// Explorer style: one name alone, several each in quotes); the old
/// style's hook gets LBSELCHSTRING with CD_LBSELADD, CD_LBSELSUB or
/// CD_LBSELNOITEMS, the Explorer style's CDN_SELCHANGE.
fn multi_selchange(h: usize) {
    let Some(d) = state(h) else { return };
    // SAFETY: a plain call.
    let l = unsafe { GetDlgItem(h, LST1) };
    // SAFETY: plain calls on our list.
    let n = unsafe { SendMessageW(l, LB_GETCOUNT, 0, 0) }.max(0) as usize;
    let mut names: Vec<Vec<u16>> = Vec::new();
    for k in 0..n {
        // SAFETY: as above.
        if unsafe { SendMessageW(l, LB_GETSEL, k, 0) } > 0 {
            // SAFETY: as above.
            let i = unsafe { SendMessageW(l, LB_GETITEMDATA, k, 0) } as usize;
            if let Some(e) = d.entries.get(i).filter(|e| !e.dir) {
                names.push(e.name.clone());
            }
        }
    }
    let mut text: Vec<u16> = Vec::new();
    if d.legacy || names.len() == 1 {
        for (i, name) in names.iter().enumerate() {
            if i > 0 {
                text.push(32);
            }
            text.extend_from_slice(name);
        }
    } else {
        for (i, name) in names.iter().enumerate() {
            if i > 0 {
                text.push(32);
            }
            text.push(u16::from(b'"'));
            text.extend_from_slice(name);
            text.push(u16::from(b'"'));
        }
    }
    if !names.is_empty() {
        let s = z(&text);
        // SAFETY: NUL-terminated text.
        unsafe { SetDlgItemTextW(h, EDT1, s.as_ptr()) };
    }
    let before = d.selected;
    d.selected = names.len();
    let (legacy, lbselch, ofn_hook) = (d.legacy, d.lbselch, d.hook.is_some());
    if legacy && ofn_hook {
        // SAFETY: a plain call.
        let caret = unsafe { SendMessageW(l, LB_GETCARETINDEX, 0, 0) };
        let code: isize = if names.is_empty() {
            -1 // CD_LBSELNOITEMS
        } else if names.len() >= before {
            2 // CD_LBSELADD
        } else {
            1 // CD_LBSELSUB
        };
        if let Some(d) = state(h) {
            call_hook(d, h, lbselch, LST1 as usize, (caret & 0xFFFF) | (code << 16));
        }
    } else {
        notify(h, CDN_SELCHANGE);
    }
}

/// OK with several names: each must be a name a file may have, and be
/// there with OFN_FILEMUSTEXIST; then the folder and the names are
/// written (as `write_multi` says), the hook is asked, and the dialog
/// ends.
fn multi_ok(h: usize, names: Vec<Vec<u16>>) {
    let Some(d) = state(h) else { return };
    let flags = d.flags;
    let folder = d.folder.clone();
    for n in &names {
        if flags & OFN_NOVALIDATE == 0 && invalid(n) {
            message(h, &format!("{}\nThe file name is not valid.", lossy(n)), None, MB_OK | MB_ICONEXCLAMATION);
            return;
        }
        if flags & OFN_FILEMUSTEXIST != 0 {
            let (p, _) = resolve(&folder, n);
            if !exists(&p) {
                message(h, &format!("{}\nFile not found.\nCheck the file name and try again.", lossy(n)), None, MB_OK | MB_ICONEXCLAMATION);
                return;
            }
        }
    }
    let Some(d) = state(h) else { return };
    let too_small = write_multi(d, h, &names);
    let refused = if d.legacy {
        if d.hook.is_some() {
            let (msg, ofn) = (d.fileok, d.ofn as isize);
            call_hook(d, h, msg, 0, ofn) != 0
        } else {
            false
        }
    } else {
        notify(h, CDN_FILEOK) != 0
    };
    if refused {
        return;
    }
    if too_small {
        crate::set_error(FNERR_BUFFERTOOSMALL);
        finish(h, 2);
        return;
    }
    finish(h, 1);
}

/// Writes several files (measured in the old style; the Explorer style as
/// documented): the old style writes the folder with its backslash, then
/// each name after a space, and one NUL (`C:\dir\ a.txt b.txt`); the
/// Explorer style the folder, each name after a NUL, and two NULs at the
/// end (`C:\dir`, `a.txt`, `b.txt`). nFileOffset is where the first name
/// starts, nFileExtension 0; the file title is not written. A buffer too
/// small gets the size needed in its first WORD (both offsets 0); whether
/// it was.
fn write_multi(d: &mut Dlg, h: usize, names: &[Vec<u16>]) -> bool {
    let ansi = d.ansi;
    // SAFETY: the caller's structure.
    let o = unsafe { &mut *d.ofn };
    let mut out: Vec<u16> = d.folder.clone();
    let first;
    if d.legacy {
        if out.last() != Some(&BS) {
            out.push(BS);
        }
        for n in names {
            out.push(32);
            out.extend_from_slice(n);
        }
        first = d.folder.len() + usize::from(d.folder.last() != Some(&BS)) + 1;
    } else {
        first = out.len() + 1;
        for n in names {
            out.push(0);
            out.extend_from_slice(n);
        }
        out.push(0);
    }
    // The whole thing and the offset of the first name, in the caller's
    // units (bytes for the ANSI calls).
    let (len_u, first_u) = if ansi { (to_ansi(&out).len(), to_ansi(&out[..first]).len()) } else { (out.len(), first) };
    o.filter_index = filter_index(d, h);
    o.file_offset = first_u as u16;
    o.file_extension = 0;
    if o.file == 0 {
        return false;
    }
    if len_u + 1 > o.max_file as usize {
        o.file_offset = 0;
        let n = (len_u + 1) as u16;
        // SAFETY: the caller's buffer holds at least one character.
        unsafe { (o.file as *mut u8).cast::<[u8; 2]>().write_unaligned(n.to_le_bytes()) };
        return true;
    }
    put(o.file, &out, o.max_file as usize, ansi, false);
    false
}

/// Writes `s` and a NUL to the caller's buffer of `max` characters (bytes
/// for the ANSI calls), cut to fit.
pub fn put_text(p: usize, s: &[u16], max: usize, ansi: bool) {
    put(p, s, max, ansi, false);
}

/// Writes `s` and a NUL (two with `double`) to the caller's buffer of
/// `max` characters, cut to fit.
fn put(p: usize, s: &[u16], max: usize, ansi: bool, double: bool) {
    if max == 0 {
        return;
    }
    if ansi {
        let mut b = to_ansi(s);
        b.truncate(max - 1);
        b.push(0);
        if double && b.len() < max {
            b.push(0);
        }
        // SAFETY: at most `max` bytes into the caller's buffer.
        unsafe { core::ptr::copy_nonoverlapping(b.as_ptr(), p as *mut u8, b.len()) };
    } else {
        let mut w = s.to_vec();
        w.truncate(max - 1);
        w.push(0);
        if double && w.len() < max {
            w.push(0);
        }
        // SAFETY: at most `max` characters.
        unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), p as *mut u16, w.len()) };
    }
}

/// Ends the dialog (1 OK, 0 Cancel, 2 an error); the current directory
/// becomes the folder shown.
fn finish(h: usize, result: isize) {
    let Some(d) = state(h) else { return };
    if d.flags & OFN_NOCHANGEDIR == 0 {
        set_current_dir(&d.folder);
    } else {
        set_current_dir(&d.start_dir);
    }
    if result != 1 && result != 2 {
        crate::set_error(0);
    }
    // SAFETY: our dialog.
    unsafe { EndDialog(h, result) };
}

/// The CDM_* messages (Explorer style): text in the caller's kind.
fn cdm(h: usize, m: u32, wp: usize, lp: isize) -> isize {
    let Some(d) = state(h) else { return -1 };
    let ansi = d.ansi;
    let give = |s: &[u16]| -> isize {
        let need = if ansi { to_ansi(s).len() + 1 } else { s.len() + 1 };
        if lp != 0 && wp >= need {
            put(lp as usize, s, wp, ansi, false);
        }
        need as isize
    };
    match m {
        CDM_GETSPEC => {
            let t = item_text(h, EDT1);
            give(&t)
        }
        CDM_GETFILEPATH => {
            let t = item_text(h, EDT1);
            let (p, _) = resolve(&d.folder, &t);
            give(&p)
        }
        CDM_GETFOLDERPATH => {
            let f = d.folder.clone();
            give(&f)
        }
        CDM_GETFOLDERIDLIST => -1,
        CDM_SETCONTROLTEXT => {
            let id = if wp as i32 == CMB13 { EDT1 } else { wp as i32 };
            let t = z(&text_at(lp as usize, ansi));
            // SAFETY: NUL-terminated text.
            unsafe { SetDlgItemTextW(h, id, t.as_ptr()) };
            1
        }
        CDM_HIDECONTROL => {
            let id = if wp as i32 == CMB13 { EDT1 } else { wp as i32 };
            // SAFETY: plain calls.
            unsafe { ShowWindow(GetDlgItem(h, id), SW_HIDE) };
            1
        }
        CDM_SETDEFEXT => {
            d.def_ext = if lp != 0 { Some(text_at(lp as usize, ansi)) } else { None };
            1
        }
        _ => -1,
    }
}

// ------------------------------------------------------------- drawing

const TEXT: u32 = 0x1B1F26;
const TEXT_DIM: u32 = 0x6B7380;
const WHITE: u32 = 0xFFFFFF;
const SEL_INACTIVE: u32 = 0xD5DCE8;
const FOLDER: u32 = 0xE8B04A;
const FOLDER_DARK: u32 = 0xB9852A;
const PAGE_EDGE: u32 = 0x8A93A0;
const DRIVE: u32 = 0x6B7380;

fn accent() -> u32 {
    opos_winabi::theme::ACCENT & 0xFF_FFFF
}

/// Fills `r` with 0xRRGGBB.
fn fill(dc: usize, r: &Rect, c: u32) {
    // SAFETY: a brush made and freed here.
    unsafe {
        let b = CreateSolidBrush(rgb(c));
        FillRect(dc, r, b);
        DeleteObject(b);
    }
}

/// A shape drawn with a fill and an outline.
fn shape(dc: usize, fillc: u32, edge: u32, f: impl FnOnce(usize)) {
    // SAFETY: objects made, selected, restored and freed here.
    unsafe {
        let b = CreateSolidBrush(rgb(fillc));
        let p = CreatePen(0, 1, rgb(edge));
        let ob = SelectObject(dc, b);
        let op = SelectObject(dc, p);
        f(dc);
        SelectObject(dc, ob);
        SelectObject(dc, op);
        DeleteObject(b);
        DeleteObject(p);
    }
}

/// A small icon at (x, y), 16 by 16: a folder, a page or a drive.
fn icon(dc: usize, x: i32, y: i32, kind: u8) {
    match kind {
        // A folder: its tab, then its body.
        0 => shape(dc, FOLDER, FOLDER_DARK, |dc| {
            // SAFETY: drawing into the item's DC.
            unsafe {
                RoundRect(dc, x + 1, y + 2, x + 8, y + 6, 2, 2);
                RoundRect(dc, x + 1, y + 4, x + 16, y + 14, 3, 3);
            }
        }),
        // A page with its corner folded.
        1 => shape(dc, WHITE, PAGE_EDGE, |dc| {
            let pts = [[x + 3, y + 1], [x + 10, y + 1], [x + 13, y + 4], [x + 13, y + 15], [x + 3, y + 15]];
            // SAFETY: as above.
            unsafe {
                Polygon(dc, pts.as_ptr(), pts.len() as i32);
                MoveToEx(dc, x + 10, y + 1, core::ptr::null_mut());
                LineTo(dc, x + 10, y + 4);
                LineTo(dc, x + 13, y + 4);
            }
        }),
        // A drive: a box with a light.
        _ => {
            shape(dc, 0xE3E6EB, DRIVE, |dc| {
                // SAFETY: as above.
                unsafe { RoundRect(dc, x + 1, y + 5, x + 16, y + 13, 3, 3) };
            });
            fill(dc, &Rect { left: x + 11, top: y + 8, right: x + 13, bottom: y + 10 }, 0x2FA84F);
        }
    }
}

fn draw_item(h: usize, di: &DrawItem) {
    let Some(d) = state(h) else { return };
    let dc = di.dc;
    let r = di.rect;
    if di.item_id == u32::MAX {
        fill(dc, &r, WHITE);
        return;
    }
    let selected = di.state & ODS_SELECTED != 0;
    // SAFETY: a plain call.
    let focused = unsafe { GetFocus() } == di.item;
    let back = if selected {
        if focused || di.ctl_id == CMB2 as u32 { accent() } else { SEL_INACTIVE }
    } else {
        WHITE
    };
    let fore = if selected && back != SEL_INACTIVE { WHITE } else { TEXT };
    fill(dc, &r, back);
    // SAFETY: drawing into the control's DC.
    let old_font = unsafe { SelectObject(dc, d.font) };
    // SAFETY: as above.
    unsafe {
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, rgb(fore));
    }
    let cy = (r.top + r.bottom) / 2 - 8;
    if di.ctl_id == LST1 as u32 {
        if let Some(e) = d.entries.get(di.data) {
            icon(dc, r.left + 4, cy, if e.dir { 0 } else { 1 });
            let mut tr = Rect { left: r.left + 26, top: r.top, right: r.right - 4, bottom: r.bottom };
            if !e.dir {
                let s = size_text(e.size);
                let mut sr = Rect { left: r.right - 90, top: r.top, right: r.right - 6, bottom: r.bottom };
                // SAFETY: as above.
                unsafe {
                    SetTextColor(dc, rgb(if fore == WHITE { WHITE } else { TEXT_DIM }));
                    DrawTextW(dc, s.as_ptr(), s.len() as i32, &mut sr, DT_RIGHT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
                    SetTextColor(dc, rgb(fore));
                }
                tr.right = r.right - 96;
            }
            // SAFETY: as above.
            unsafe { DrawTextW(dc, e.name.as_ptr(), e.name.len() as i32, &mut tr, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS) };
        }
    } else if di.ctl_id == CMB2 as u32 {
        if let Some(p) = d.places.get(di.data) {
            let indent = if di.state & ODS_COMBOBOXEDIT != 0 { 0 } else { p.level as i32 * 12 };
            icon(dc, r.left + 4 + indent, cy, if p.drive { 2 } else { 0 });
            let label: Vec<u16> = if p.drive { format!("Drive {}", lossy(&p.name)).encode_utf16().collect() } else { p.name.clone() };
            let mut tr = Rect { left: r.left + 26 + indent, top: r.top, right: r.right - 4, bottom: r.bottom };
            // SAFETY: as above.
            unsafe { DrawTextW(dc, label.as_ptr(), label.len() as i32, &mut tr, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS) };
        }
    }
    if di.state & ODS_FOCUS != 0 && !selected && di.ctl_id == LST1 as u32 {
        shape(dc, WHITE, accent(), |dc| {
            // SAFETY: an outline only (a hollow brush).
            unsafe {
                let ob = SelectObject(dc, GetStockObject(NULL_BRUSH));
                Rectangle(dc, r.left, r.top, r.right, r.bottom);
                SelectObject(dc, ob);
            }
        });
    }
    // SAFETY: as above.
    unsafe { SelectObject(dc, old_font) };
}

// ------------------------------------------------------------- exports

#[unsafe(no_mangle)]
pub extern "system" fn GetOpenFileNameW(ofn: *mut Ofn) -> i32 {
    run(ofn, false, false)
}

#[unsafe(no_mangle)]
pub extern "system" fn GetOpenFileNameA(ofn: *mut Ofn) -> i32 {
    run(ofn, false, true)
}

#[unsafe(no_mangle)]
pub extern "system" fn GetSaveFileNameW(ofn: *mut Ofn) -> i32 {
    run(ofn, true, false)
}

#[unsafe(no_mangle)]
pub extern "system" fn GetSaveFileNameA(ofn: *mut Ofn) -> i32 {
    run(ofn, true, true)
}

/// GetFileTitle (measured on Windows 11 with names that are not there):
/// the last component after a `\` or `:`, a trailing `\` or `\.`
/// dropped first (`C:\x\` gives `x`); `/` is no separator, and the
/// characters are not checked (`a*b`, `a<b.txt`). 0, or the size needed
/// (with the NUL) when `len` is too small or the buffer NULL; -10 for an
/// empty name, -6 for one ending in two backslashes. (For a file that is there, Windows gives the shell's
/// display name, without the extension when Explorer hides extensions;
/// for a drive, its label: OpOS gives the name.)
fn file_title(name: &[u16], out: usize, len: u16, ansi: bool) -> i16 {
    let mut n = name;
    if n.len() > 1 && n.last() == Some(&BS) {
        n = &n[..n.len() - 1];
        if n.last() == Some(&BS) {
            return -6;
        }
    } else if n.len() > 2 && n.ends_with(&[BS, DOT]) {
        n = &n[..n.len() - 2];
    }
    let i = n.iter().rposition(|c| *c == BS || *c == COLON).map_or(0, |i| i + 1);
    let t = &n[i..];
    if t.is_empty() {
        return -10;
    }
    let need = if ansi { to_ansi(t).len() + 1 } else { t.len() + 1 };
    if (len as usize) < need || out == 0 {
        return need as i16;
    }
    put(out, t, len as usize, ansi, false);
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn GetFileTitleW(name: *const u16, out: *mut u16, len: u16) -> i16 {
    file_title(&wide_at(name as usize), out as usize, len, false)
}

#[unsafe(no_mangle)]
pub extern "system" fn GetFileTitleA(name: *const u8, out: *mut u8, len: u16) -> i16 {
    file_title(&ansi_at(name as usize), out as usize, len, true)
}
