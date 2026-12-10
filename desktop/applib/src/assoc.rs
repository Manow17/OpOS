//! Which program opens a file, by its extension: the File Manager's small
//! association table. OpOS keeps no associations in the registry yet;
//! this table is all there is.
//!
//! | Extensions | Type shown | Opened by |
//! | --- | --- | --- |
//! | exe | Application | itself (run, in its folder) |
//! | bmp, dib | Bitmap image | the Image Viewer |
//! | png | PNG image | the Image Viewer |
//! | jpg, jpeg, jpe, jfif | JPEG image | the Image Viewer |
//! | txt | Text document | Notepad |
//! | log | Log file | Notepad |
//! | ini, inf | Configuration settings | Notepad |
//! | csv, md, c, h, rs, json, xml, toml, rc | (their own names) | Notepad |
//! | dll | Application extension | nothing |
//! | ttf | Font file | nothing |
//!
//! Anything else is "XYZ file" (its extension in capitals; "File" without
//! one) and opens with nothing.

use alloc::format;
use alloc::string::String;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opener {
    /// The file is a program: run it.
    Run,
    Viewer,
    Notepad,
    Nothing,
}

/// (extension, type shown, opener).
pub const TABLE: &[(&str, &str, Opener)] = &[
    ("exe", "Application", Opener::Run),
    ("bmp", "Bitmap image", Opener::Viewer),
    ("dib", "Bitmap image", Opener::Viewer),
    ("png", "PNG image", Opener::Viewer),
    ("jpg", "JPEG image", Opener::Viewer),
    ("jpeg", "JPEG image", Opener::Viewer),
    ("jpe", "JPEG image", Opener::Viewer),
    ("jfif", "JPEG image", Opener::Viewer),
    ("txt", "Text document", Opener::Notepad),
    ("log", "Log file", Opener::Notepad),
    ("ini", "Configuration settings", Opener::Notepad),
    ("inf", "Setup information", Opener::Notepad),
    ("csv", "CSV file", Opener::Notepad),
    ("md", "Markdown file", Opener::Notepad),
    ("c", "C source file", Opener::Notepad),
    ("h", "C header file", Opener::Notepad),
    ("rs", "Rust source file", Opener::Notepad),
    ("json", "JSON file", Opener::Notepad),
    ("xml", "XML file", Opener::Notepad),
    ("toml", "TOML file", Opener::Notepad),
    ("rc", "Resource script", Opener::Notepad),
    ("dll", "Application extension", Opener::Nothing),
    ("ttf", "Font file", Opener::Nothing),
];

/// The program each opener starts, by its boot name.
pub const VIEWER: &str = "viewer.exe";
pub const NOTEPAD: &str = "notepad.exe";

/// A name's extension: what follows its last point, if that is not the
/// first character and something follows.
pub fn extension(name: &str) -> Option<&str> {
    let i = name.rfind('.')?;
    (i > 0 && i + 1 < name.len()).then(|| &name[i + 1..])
}

fn entry(name: &str) -> Option<&'static (&'static str, &'static str, Opener)> {
    let ext = extension(name)?;
    TABLE.iter().find(|(e, _, _)| e.eq_ignore_ascii_case(ext))
}

/// What opens a file named `name`.
pub fn opener(name: &str) -> Opener {
    entry(name).map_or(Opener::Nothing, |e| e.2)
}

/// The type a file named `name` is shown as.
pub fn type_name(name: &str) -> String {
    match (entry(name), extension(name)) {
        (Some(e), _) => String::from(e.1),
        (None, Some(ext)) => format!("{} file", ext.to_uppercase()),
        (None, None) => String::from("File"),
    }
}

/// Whether the Image Viewer shows files named `name`.
pub fn is_image(name: &str) -> bool {
    opener(name) == Opener::Viewer
}

/// The command line that opens `path` (None: nothing opens it; a
/// program runs as itself).
pub fn command(path: &str) -> Option<String> {
    let name = crate::paths::file_name(path);
    match opener(name) {
        Opener::Run => Some(crate::paths::quote(path)),
        Opener::Viewer => Some(format!("{VIEWER} {}", crate::paths::quote(path))),
        Opener::Notepad => Some(format!("{NOTEPAD} {}", crate::paths::quote(path))),
        Opener::Nothing => None,
    }
}
