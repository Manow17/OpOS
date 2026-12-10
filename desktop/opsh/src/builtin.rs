//! opsh's own commands. Each writes to `out` (and its complaints to
//! `err`) and gives an exit code: 0 when it did what it was asked, 1 when
//! not.

use crate::line::Word;
use crate::sys::{self, Entry, Out};
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;

pub const NAMES: &[&str] = &["cd", "chdir", "cls", "copy", "del", "erase", "dir", "echo", "exit", "help", "md", "mkdir", "rd", "rmdir", "set", "title", "type"];

const HELP: &str = "\
cd [DIR]          shows or changes the current directory (and drive)\r
cls               clears the console\r
copy FROM [TO]    copies files (FROM may have * and ?)\r
del FILE...       deletes files (* and ? allowed)\r
dir [DIR|FILES]   lists a directory\r
echo [TEXT]       writes TEXT\r
exit [CODE]       ends opsh\r
help              shows this\r
md DIR...         makes directories (and those above them)\r
rd [/s] DIR...    removes empty directories (/s: and all they hold)\r
set [NAME[=TEXT]] shows, sets or (no TEXT) removes variables\r
title TEXT        sets the window's title\r
type FILE...      writes files out\r
Anything else is a program to start. a | b pipes a's output to b;\r
< FILE, > FILE, >> FILE, 2> FILE and 2>&1 redirect; %NAME% is a\r
variable's value, %ERRORLEVEL% the last command's exit code.\r
";

/// What a built-in may change in the shell.
pub struct Context<'a> {
    pub out: Out,
    pub err: Out,
    pub title: &'a mut String,
    pub exit: &'a mut Option<u32>,
    pub errorlevel: u32,
    /// Set when the console was cleared (the next prompt goes on its
    /// first line).
    pub cleared: &'a mut bool,
}

fn error_text(e: u32) -> &'static str {
    match e {
        2 => "not found",
        3 => "path not found",
        5 => "access denied",
        32 => "in use",
        80 | 183 => "already exists",
        145 => "directory not empty",
        267 => "not a directory",
        _ => "failed",
    }
}

fn complain(c: &Context, what: &str, e: u32) -> u32 {
    c.err.write(&format!("{what}: {} (error {e})\r\n", error_text(e)));
    1
}

fn has_wildcard(s: &str) -> bool {
    s.contains(['*', '?'])
}

/// The directory part of a path, with its separator ("" for none).
fn dir_part(path: &str) -> &str {
    match path.rfind(['\\', '/', ':']) {
        Some(i) => &path[..=i],
        None => "",
    }
}

fn join(dir: &str, name: &str) -> String {
    if dir.is_empty() || dir.ends_with(['\\', '/', ':']) { format!("{dir}{name}") } else { format!("{dir}\\{name}") }
}

/// 1234567 as "1,234,567".
fn grouped(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

pub fn run(name: &str, args: &[Word], c: &mut Context) -> u32 {
    let texts: Vec<&str> = args.iter().map(|w| w.text.as_str()).collect();
    match name {
        "cd" | "chdir" => cd(&texts, c),
        "cls" => {
            if c.out.is_console() && sys::clear(c.out.h) {
                *c.cleared = true;
            } else {
                c.out.write("\x0c");
            }
            0
        }
        "copy" => copy(&texts, c),
        "del" | "erase" => del(&texts, c),
        "dir" => dir(&texts, c),
        "echo" => {
            let raw: Vec<&str> = args.iter().map(|w| w.raw.as_str()).collect();
            c.out.write(&format!("{}\r\n", raw.join(" ")));
            0
        }
        "exit" => {
            let code = texts.first().map_or(Some(c.errorlevel), |t| t.parse::<i64>().ok().map(|v| v as u32));
            match code {
                Some(v) => {
                    *c.exit = Some(v);
                    v
                }
                None => {
                    c.err.write("exit: the code must be a number\r\n");
                    1
                }
            }
        }
        "help" => {
            c.out.write(HELP);
            0
        }
        "md" | "mkdir" => md(&texts, c),
        "rd" | "rmdir" => rd(&texts, c),
        "set" => {
            let raw: Vec<&str> = args.iter().map(|w| w.raw.as_str()).collect();
            set(&raw.join(" "), c)
        }
        "title" => {
            let raw: Vec<&str> = args.iter().map(|w| w.raw.as_str()).collect();
            *c.title = raw.join(" ");
            sys::set_title(c.title);
            0
        }
        "type" => type_files(&texts, c),
        _ => 1,
    }
}

fn cd(args: &[&str], c: &mut Context) -> u32 {
    let args: Vec<&str> = args.iter().copied().filter(|a| !a.eq_ignore_ascii_case("/d")).collect();
    let Some(path) = args.first() else {
        c.out.write(&format!("{}\r\n", sys::current_dir()));
        return 0;
    };
    // A drive alone ("D:") is its root: opsh keeps one current directory.
    let path = if path.len() == 2 && path.ends_with(':') { format!("{path}\\") } else { path.to_string() };
    match sys::set_current_dir(&path) {
        Ok(()) => 0,
        Err(e) => complain(c, &format!("cd: {path}"), e),
    }
}

/// The entries `spec` names: a directory's, or those a pattern (or a
/// file name) matches. Also the directory they are in.
fn entries(spec: &str) -> Result<(String, Vec<Entry>), u32> {
    if sys::is_dir(spec) {
        let all = sys::find(&join(spec, "*")).or_else(|e| if e == sys::ERROR_FILE_NOT_FOUND { Ok(Vec::new()) } else { Err(e) })?;
        return Ok((spec.to_string(), all));
    }
    let found = sys::find(spec)?;
    let dir = dir_part(spec);
    Ok((if dir.is_empty() { String::from(".") } else { dir.to_string() }, found))
}

fn dir(args: &[&str], c: &mut Context) -> u32 {
    let spec = args.iter().find(|a| !a.starts_with('/')).copied().unwrap_or(".");
    let (d, mut list) = match entries(spec) {
        Ok(x) => x,
        Err(e) => return complain(c, &format!("dir: {spec}"), e),
    };
    list.sort_by(|a, b| {
        let da = a.attributes & sys::ATTR_DIRECTORY == 0;
        let db = b.attributes & sys::ATTR_DIRECTORY == 0;
        da.cmp(&db).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    let mut s = format!(" Directory of {}\r\n\r\n", sys::full_path(&d));
    let (mut files, mut dirs, mut bytes) = (0u32, 0u32, 0u64);
    for e in &list {
        if e.attributes & sys::ATTR_DIRECTORY != 0 {
            dirs += 1;
            s.push_str(&format!("{:>14}  {}\r\n", "<DIR>", e.name));
        } else {
            files += 1;
            bytes += e.size;
            s.push_str(&format!("{:>14}  {}\r\n", grouped(e.size), e.name));
        }
    }
    let plural = |n: u32, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
    s.push_str(&format!("{:>16}{}, {} bytes; {}\r\n", "", plural(files, "file", "files"), grouped(bytes), plural(dirs, "directory", "directories")));
    c.out.write(&s);
    0
}

fn type_files(args: &[&str], c: &mut Context) -> u32 {
    if args.is_empty() {
        c.err.write("type: which file?\r\n");
        return 1;
    }
    let mut rc = 0;
    for f in args {
        match read_file(f) {
            Ok(data) => {
                c.out.write_file_bytes(&data);
            }
            Err(e) => rc = complain(c, &format!("type: {f}"), e),
        }
    }
    rc
}

fn read_file(path: &str) -> Result<Vec<u8>, u32> {
    let h = sys::open_read(path)?;
    let mut data = Vec::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        match sys::read(h, &mut buf) {
            Some(0) => break,
            Some(n) => data.extend_from_slice(&buf[..n]),
            None => {
                let e = sys::last_error();
                sys::close(h);
                return Err(e);
            }
        }
    }
    sys::close(h);
    Ok(data)
}

fn copy_file(from: &str, to: &str) -> Result<(), u32> {
    let data = read_file(from)?;
    let h = sys::open_write(to, false)?;
    let ok = Out::new(h).write_bytes(&data);
    let e = sys::last_error();
    sys::close(h);
    if ok { Ok(()) } else { Err(e) }
}

fn copy(args: &[&str], c: &mut Context) -> u32 {
    let args: Vec<&str> = args.iter().copied().filter(|a| !a.starts_with('/')).collect();
    let Some(&from) = args.first() else {
        c.err.write("copy: copy what?\r\n");
        return 1;
    };
    let to = args.get(1).copied().unwrap_or(".");
    let sources: Vec<String> = if has_wildcard(from) {
        match sys::find(from) {
            Ok(list) => list.iter().filter(|e| e.attributes & sys::ATTR_DIRECTORY == 0).map(|e| join(dir_part(from), &e.name)).collect(),
            Err(e) => return complain(c, &format!("copy: {from}"), e),
        }
    } else {
        vec![from.to_string()]
    };
    let into_dir = sys::is_dir(to);
    if sources.len() > 1 && !into_dir {
        c.err.write(&format!("copy: {to} must be a directory to copy several files into\r\n"));
        return 1;
    }
    let mut copied = 0;
    let mut rc = 0;
    for s in &sources {
        let name = &s[dir_part(s).len()..];
        let dest = if into_dir { join(to, name) } else { to.to_string() };
        match copy_file(s, &dest) {
            Ok(()) => copied += 1,
            Err(e) => rc = complain(c, &format!("copy: {s}"), e),
        }
    }
    c.out.write(&format!("{copied} file{} copied\r\n", if copied == 1 { "" } else { "s" }));
    if copied == 0 { 1 } else { rc }
}

fn del(args: &[&str], c: &mut Context) -> u32 {
    let args: Vec<&str> = args.iter().copied().filter(|a| !a.starts_with('/')).collect();
    if args.is_empty() {
        c.err.write("del: delete what?\r\n");
        return 1;
    }
    let mut rc = 0;
    for a in args {
        if sys::is_dir(a) {
            c.err.write(&format!("del: {a} is a directory (rd removes directories)\r\n"));
            rc = 1;
            continue;
        }
        let list = match sys::find(a) {
            Ok(l) => l,
            Err(e) => {
                rc = complain(c, &format!("del: {a}"), e);
                continue;
            }
        };
        for e in list.iter().filter(|e| e.attributes & sys::ATTR_DIRECTORY == 0) {
            let p = join(dir_part(a), &e.name);
            if let Err(err) = sys::delete_file(&p) {
                rc = complain(c, &format!("del: {p}"), err);
            }
        }
    }
    rc
}

fn md(args: &[&str], c: &mut Context) -> u32 {
    if args.is_empty() {
        c.err.write("md: make what?\r\n");
        return 1;
    }
    let mut rc = 0;
    for a in args {
        if sys::attributes(a).is_some() {
            c.err.write(&format!("md: {a} already exists\r\n"));
            rc = 1;
            continue;
        }
        // Each directory above it that is missing, then it.
        let full = sys::full_path(a);
        let mut at = 0;
        let mut result = Ok(());
        while let Some(i) = full[at..].find('\\').map(|i| at + i) {
            let part = &full[..i];
            at = i + 1;
            if part.ends_with(':') || part.is_empty() || sys::is_dir(part) {
                continue;
            }
            result = sys::create_dir(part);
            if result.is_err() {
                break;
            }
        }
        if result.is_ok() {
            result = sys::create_dir(&full);
        }
        if let Err(e) = result {
            rc = complain(c, &format!("md: {a}"), e);
        }
    }
    rc
}

/// Removes directory `path` and all it holds.
fn remove_tree(path: &str) -> Result<(), u32> {
    let list = match sys::find(&join(path, "*")) {
        Ok(l) => l,
        Err(sys::ERROR_FILE_NOT_FOUND) => Vec::new(),
        Err(e) => return Err(e),
    };
    for e in list {
        let p = join(path, &e.name);
        if e.attributes & sys::ATTR_DIRECTORY != 0 {
            remove_tree(&p)?;
        } else {
            sys::delete_file(&p)?;
        }
    }
    sys::remove_dir(path)
}

fn rd(args: &[&str], c: &mut Context) -> u32 {
    let tree = args.iter().any(|a| a.eq_ignore_ascii_case("/s"));
    let dirs: Vec<&str> = args.iter().copied().filter(|a| !a.starts_with('/')).collect();
    if dirs.is_empty() {
        c.err.write("rd: remove what?\r\n");
        return 1;
    }
    let mut rc = 0;
    for d in dirs {
        let r = if tree { remove_tree(d) } else { sys::remove_dir(d) };
        if let Err(e) = r {
            rc = complain(c, &format!("rd: {d}"), e);
        }
    }
    rc
}

fn set(text: &str, c: &mut Context) -> u32 {
    let text = text.trim();
    if text.is_empty() {
        let mut s = String::new();
        for v in sys::environment().iter().filter(|v| !v.starts_with('=')) {
            s.push_str(v);
            s.push_str("\r\n");
        }
        c.out.write(&s);
        return 0;
    }
    match text.split_once('=') {
        Some((name, value)) if !name.is_empty() => {
            let ok = sys::set_env(name, if value.is_empty() { None } else { Some(value) });
            // Removing a variable that is not there is not a failure.
            u32::from(!ok && !value.is_empty())
        }
        Some(_) => {
            c.err.write("set: a variable needs a name\r\n");
            1
        }
        None => {
            let prefix = text.to_lowercase();
            let mut s = String::new();
            for v in sys::environment().iter().filter(|v| !v.starts_with('=') && v.to_lowercase().starts_with(&prefix)) {
                s.push_str(v);
                s.push_str("\r\n");
            }
            if s.is_empty() {
                c.err.write(&format!("set: no variable starts with {text}\r\n"));
                return 1;
            }
            c.out.write(&s);
            0
        }
    }
}
