//! Paths as the File Manager and the Image Viewer handle them: drive
//! paths with backslashes (`C:\`, `C:\ctests\pictures`), compared without
//! case as Windows compares them.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

/// `name` in folder `dir`.
pub fn join(dir: &str, name: &str) -> String {
    if dir.ends_with('\\') { format!("{dir}{name}") } else { format!("{dir}\\{name}") }
}

/// The folder holding `path` (`C:\a\b` is in `C:\a`, `C:\a` in `C:\`);
/// None for a drive's root.
pub fn parent(path: &str) -> Option<String> {
    let t = path.trim_end_matches('\\');
    let i = t.rfind('\\')?;
    let p = &t[..i];
    Some(if p.len() == 2 && p.ends_with(':') { format!("{p}\\") } else { String::from(p) })
}

/// The last part of `path` (the drive itself for a root: `C:`).
pub fn file_name(path: &str) -> &str {
    let t = path.trim_end_matches('\\');
    t.rfind('\\').map_or(t, |i| &t[i + 1..])
}

/// `path` in double quotes if it has a space (for a command line).
pub fn quote(path: &str) -> String {
    if path.contains(' ') { format!("\"{path}\"") } else { String::from(path) }
}

/// The first argument of a command line's arguments: in double quotes, or
/// up to the first space; None if there is none.
pub fn first_argument(args: &str) -> Option<String> {
    let a = args.trim();
    if a.is_empty() {
        return None;
    }
    Some(String::from(match a.strip_prefix('"') {
        Some(q) => q.split('"').next().unwrap_or(q),
        None => a.split(' ').next().unwrap_or(a),
    }))
}

/// A typed path made whole: quotes and spaces around it dropped, `/` as
/// `\`, the drive letter in capitals, `.` and `..` resolved, doubled and
/// trailing backslashes dropped (`c:` is `C:\`). Relative paths are taken
/// in `base` (a folder). None if it is not a drive path.
pub fn normalize(typed: &str, base: Option<&str>) -> Option<String> {
    let t = typed.trim().trim_matches('"').trim().replace('/', "\\");
    let full = if t.len() >= 2 && t.as_bytes()[1] == b':' {
        t
    } else if let Some(b) = base {
        if let Some(rest) = t.strip_prefix('\\') {
            // From the root of base's drive.
            format!("{}\\{rest}", &b[..2])
        } else {
            join(b, &t)
        }
    } else {
        return None;
    };
    let drive = full.as_bytes()[0];
    if !drive.is_ascii_alphabetic() {
        return None;
    }
    let mut parts: Vec<&str> = Vec::new();
    for p in full[2..].split('\\') {
        match p {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            p => parts.push(p),
        }
    }
    let mut out = format!("{}:\\", char::from(drive.to_ascii_uppercase()));
    out.push_str(&parts.join("\\"));
    Some(out)
}

/// Whether `path` is `folder` or inside it (without case).
pub fn is_within(path: &str, folder: &str) -> bool {
    let (p, f) = (path.to_lowercase(), folder.to_lowercase());
    let f = f.trim_end_matches('\\');
    p == f || p.strip_prefix(f).is_some_and(|r| r.starts_with('\\'))
}

/// Whether two paths are the same (without case).
pub fn same(a: &str, b: &str) -> bool {
    a.to_lowercase().trim_end_matches('\\') == b.to_lowercase().trim_end_matches('\\')
}

/// The characters a name cannot have.
pub const FORBIDDEN: &str = "\\ / : * ? \" < > |";

/// A name typed for a file or folder, made acceptable: spaces around it
/// and points and spaces at its end dropped (Windows drops those too).
/// Err with why if it cannot be a name.
pub fn valid_name(typed: &str) -> Result<String, &'static str> {
    let n = typed.trim().trim_end_matches(['.', ' ']);
    if n.is_empty() {
        return Err("A name cannot be empty.");
    }
    if n.chars().any(|c| (c as u32) < 32 || "\\/:*?\"<>|".contains(c)) {
        return Err("A name cannot contain any of these characters: \\ / : * ? \" < > |");
    }
    if n.chars().count() > 255 {
        return Err("A name can have at most 255 characters.");
    }
    Ok(String::from(n))
}

/// The name a copy of `name` gets in a folder where `exists` tells what
/// is taken: `a.txt` is `a - Copy.txt`, then `a - Copy (2).txt`...; a
/// folder (`folder`) keeps no extension apart.
pub fn copy_name(name: &str, folder: bool, exists: impl Fn(&str) -> bool) -> String {
    let (stem, ext) = match crate::assoc::extension(name) {
        Some(e) if !folder => (&name[..name.len() - e.len() - 1], format!(".{e}")),
        _ => (name, String::new()),
    };
    let mut n = 1;
    loop {
        let c = if n == 1 { format!("{stem} - Copy{ext}") } else { format!("{stem} - Copy ({n}){ext}") };
        if !exists(&c) {
            return c;
        }
        n += 1;
    }
}

/// The name a new folder gets: `New folder`, then `New folder (2)`...
pub fn new_folder_name(exists: impl Fn(&str) -> bool) -> String {
    let mut n = 1;
    loop {
        let c = if n == 1 { String::from("New folder") } else { format!("New folder ({n})") };
        if !exists(&c) {
            return c;
        }
        n += 1;
    }
}
