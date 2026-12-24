//! A test: the definitions in the tree are those of ARCHITECTURE.md's "The
//! shared interfaces".
//!
//! Both sides are cut into words and read as items: constants, types, public
//! fields in their order, enumerations, the functions of traits and of
//! `impl` blocks. Comments, layout, bodies, private fields and derives do
//! not count, nor do the path before a name, `mut` on a parameter and an
//! underscore before its name.

use super::waits::rust_files;
use std::fs;

/// Each Rust block of the section: words only it has, and where its items are.
const BLOCKS: &[(&str, &[&str])] = &[
    ("pub const GPU: &str", &["win/abi/src"]),
    ("pub struct PresentMemory", &["win/abi/src"]),
    ("pub trait Engine", &["kernel/src/gpu"]),
    ("pub trait Screen", &["kernel/src/gui", "desktop/edid/src"]),
    ("pub enum Format", &["gpu/types/src"]),
    ("pub trait Backend", &["gpu/types/src"]),
    ("pub fn adapters()", &["gpu/layer/src"]),
    ("pub enum Stage", &["gpu/types/src"]),
    ("pub struct Builder", &["gpu/shader/src"]),
    ("pub struct Call", &["gpu/shader/src"]),
    ("pub struct Drawing", &["gpu/jit/src", "gpu/shader-passes/src", "gpu/texture/src", "gpu/raster/src"]),
    ("pub trait Mmio", &["gpu/xe/isa/src", "gpu/xe/compiler/src", "gpu/xe/engine/src", "gpu/xe/model/src", "gpu/xe/eu/src"]),
    ("pub trait Renderer", &["desktop/compositor/src", "desktop/gfx/src"]),
    ("pub struct Case", &["gpu/scenes/src"]),
];

/// An item: what it is with its name (and the modules around it), and what
/// must be the same.
type Item = (String, String);

/// The words of Rust source, without comments.
fn words(source: &str) -> Vec<String> {
    let c: Vec<char> = source.chars().collect();
    let at = |i: usize| c.get(i).copied().unwrap_or('\0');
    let name = |ch: char| ch.is_alphanumeric() || ch == '_';
    let mut out: Vec<String> = Vec::new();
    let mut i = 0;
    while i < c.len() {
        let start = i;
        if c[i].is_whitespace() {
            i += 1;
            continue;
        } else if at(i) == '/' && at(i + 1) == '/' {
            while i < c.len() && c[i] != '\n' {
                i += 1;
            }
            continue;
        } else if at(i) == '/' && at(i + 1) == '*' {
            let mut depth = 0;
            loop {
                match (at(i), at(i + 1)) {
                    ('/', '*') => (depth, i) = (depth + 1, i + 2),
                    ('*', '/') => (depth, i) = (depth - 1, i + 2),
                    _ => i += 1,
                }
                if depth == 0 || i >= c.len() {
                    break;
                }
            }
            continue;
        } else if name(c[i]) {
            while name(at(i)) {
                i += 1;
            }
            let word: String = c[start..i].iter().collect();
            if ["r", "br"].contains(&word.as_str()) && ['"', '#'].contains(&at(i)) {
                let hashes = c[i..].iter().take_while(|h| **h == '#').count();
                if at(i + hashes) == '"' {
                    i += hashes + 1;
                    while i < c.len() && !(c[i] == '"' && (1..=hashes).all(|h| at(i + h) == '#')) {
                        i += 1;
                    }
                    i += hashes + 1;
                }
            }
        } else if c[i] == '"' || c[i] == '\'' && (at(i + 1) == '\\' || at(i + 2) == '\'') {
            let quote = c[i];
            i += 1;
            while i < c.len() && c[i] != quote {
                i += if c[i] == '\\' { 2 } else { 1 };
            }
            i += 1;
        } else if c[i] == '\'' {
            i += 1; // a lifetime
            while name(at(i)) {
                i += 1;
            }
        } else {
            i += 1;
        }
        out.push(c[start..i.min(c.len())].iter().collect());
    }
    out
}

/// Where the group that opens at `i` ends (just after its closing bracket).
fn group(w: &[String], i: usize) -> usize {
    let mut depth = 0;
    for (j, x) in w.iter().enumerate().skip(i) {
        match x.as_str() {
            "(" | "[" | "{" => depth += 1,
            ")" | "]" | "}" => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            return j + 1;
        }
    }
    w.len()
}

/// The first of `ends` from `i` on that is in no bracket opened after `i`.
fn until(w: &[String], mut i: usize, ends: &[&str]) -> usize {
    while i < w.len() && !ends.contains(&w[i].as_str()) {
        i = if ["(", "[", "{"].contains(&w[i].as_str()) { group(w, i) } else { i + 1 };
    }
    i.min(w.len())
}

/// Words made one text, without what does not count.
fn plain(w: &[String]) -> String {
    let mut out: Vec<&str> = Vec::new();
    let mut i = 0;
    while i < w.len() {
        let next = |n: usize| w.get(i + n).map_or("", |x| x.as_str());
        let last = out.last().copied().unwrap_or("");
        match w[i].as_str() {
            "#" if next(1) == "[" => {
                i = group(w, i + 1);
                continue;
            }
            // A path: only its last name.
            x if next(1) == ":" && next(2) == ":" && x.starts_with(|c: char| c.is_alphabetic()) => {
                i += 3;
                continue;
            }
            "mut" if last == "(" || last == "," => {}
            // `Name<'_>`
            "<" if next(1) == "'_" && next(2) == ">" => {
                i += 3;
                continue;
            }
            // A comma behind the last one.
            "," if [")", "]", "}", ">", ""].contains(&next(1)) => {}
            x if x.len() > 1 && next(1) == ":" => out.push(x.trim_start_matches('_')),
            x => out.push(x),
        }
        i += 1;
    }
    out.join(" ")
}

/// The items of `w` into `out`; `prefix` names what they are in, `all`:
/// everything counts as public (a trait's functions).
fn items(w: &[String], prefix: &str, all: bool, out: &mut Vec<Item>) {
    let (mut i, mut public, mut repr) = (0, false, String::new());
    while i < w.len() {
        let next = |n: usize| w.get(i + n).map_or("", |x| x.as_str());
        let word = w[i].as_str();
        let shown = public || all;
        let mut add = |kind: &str, name: &str, value: String| {
            if shown {
                out.push((format!("{prefix}{kind} {name}"), value));
            }
        };
        match word {
            "#" => {
                let at = if next(1) == "!" { i + 2 } else { i + 1 };
                let end = group(w, at);
                if next(2) == "repr" {
                    repr = plain(&w[i + 2..end]);
                }
                i = end;
                continue;
            }
            "pub" => {
                // `pub(crate)` is not public.
                public = next(1) != "(";
                i = if public { i + 1 } else { group(w, i + 1) };
                continue;
            }
            "unsafe" | "extern" | "async" => {
                i += 1;
                continue;
            }
            "const" if next(1) == "fn" || next(1) == "unsafe" => {
                i += 1;
                continue;
            }
            "const" | "type" => {
                let end = until(w, i, &[";"]);
                add(word, next(1), plain(&w[i + 2..end]));
                i = end + 1;
            }
            "static" => {
                add(word, next(1), plain(&w[i + 2..until(w, i, &["=", ";"])]));
                i = until(w, i, &[";"]) + 1;
            }
            "fn" => {
                let end = until(w, i, &[";", "{"]);
                let unsafety = if i > 0 && w[i - 1] == "unsafe" { "unsafe " } else { "" };
                add("fn", next(1), format!("{unsafety}{}", plain(&w[i + 2..end])));
                i = if w.get(end).is_some_and(|x| x == "{") { group(w, end) } else { end + 1 };
            }
            "enum" => {
                let end = until(w, i, &["{"]);
                add("enum", next(1), format!("{repr} {}", plain(&w[i + 2..group(w, end)])));
                i = group(w, end);
            }
            "struct" => {
                let end = until(w, i, &["{", "(", ";"]);
                let mut value = format!("{repr} {}", plain(&w[i + 2..end]));
                let close = if next(end - i) == ";" { end } else { group(w, end) };
                // Its public fields, in order.
                let mut f = end + 1;
                while f + 1 < close {
                    let stop = until(w, f, &[","]).min(close - 1);
                    // A `,` between `<` and `>` does not end a field.
                    let stop = angles(w, f, stop, close - 1);
                    let mut field = &w[f..stop];
                    while field.first().is_some_and(|x| x == "#") {
                        field = &field[group(field, 1)..];
                    }
                    let inner = |n: usize| field.get(n).map_or("", |x| x.as_str());
                    let restricted = inner(1) == "(" && ["crate", "super", "in"].contains(&inner(2));
                    if inner(0) == "pub" && !restricted {
                        value.push_str(&format!(" | {}", plain(&field[1..])));
                    }
                    f = stop + 1;
                }
                add("struct", next(1), value);
                i = close + usize::from(w.get(close).is_some_and(|x| x == ";"));
            }
            "trait" => {
                let body = until(w, i, &["{"]);
                let end = group(w, body);
                let mut inside = Vec::new();
                items(&w[body + 1..end - 1], "", true, &mut inside);
                let names: Vec<&str> = inside.iter().map(|(n, _)| n.as_str()).collect();
                add("trait", next(1), format!("{} | {}", plain(&w[i + 2..body]), names.join(", ")));
                for (name, value) in inside {
                    add("trait", &format!("{} {name}", next(1)), value);
                }
                i = end;
            }
            "impl" => {
                let body = until(w, i, &["{"]);
                let end = group(w, body);
                let head = &w[i + 1..body];
                if !head.iter().any(|x| x == "for") {
                    let head = if head.first().is_some_and(|x| x == "<") { &head[head.iter().position(|x| x == ">").unwrap_or(0) + 1..] } else { head };
                    let name = plain(head);
                    items(&w[body + 1..end - 1], &format!("{prefix}{} ", name.split(' ').next().unwrap_or("")), false, out);
                }
                i = end;
            }
            "mod" => {
                let open = until(w, i, &["{", ";"]);
                if w.get(open).is_some_and(|x| x == "{") {
                    let end = group(w, open);
                    items(&w[open + 1..end - 1], &format!("{prefix}{}::", next(1)), all, out);
                    i = end;
                } else {
                    i = open + 1;
                }
            }
            "use" => i = until(w, i, &[";"]) + 1,
            // Macros and what else has a body.
            "(" | "[" | "{" => i = group(w, i),
            _ => i += 1,
        }
        (public, repr) = (false, String::new());
    }
}

/// The end of the field from `f`, whose first comma is at `stop`: a comma
/// inside `<...>` is not its end.
fn angles(w: &[String], f: usize, mut stop: usize, last: usize) -> usize {
    loop {
        let open = (f..stop).filter(|&j| w[j] == "<").count();
        let shut = (f..stop).filter(|&j| w[j] == ">" && w[j - 1] != "-").count();
        if open <= shut || stop >= last {
            return stop;
        }
        stop = until(w, stop + 1, &[","]).min(last);
    }
}

/// The functions that a block names in its comments: `Type::name(..) -> T`.
fn in_comments(block: &str) -> String {
    let mut out = String::new();
    for line in block.lines().filter_map(|l| l.strip_prefix("//")) {
        let line = line.trim_start();
        let line = line.split_once(".rs: ").map_or(line, |(_, l)| l);
        let Some((path, rest)) = line.split_once('(') else { continue };
        let Some((ty, name)) = path.split_once("::") else { continue };
        let simple = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_alphanumeric() || c == '_');
        if !simple(ty) || !simple(name) || !name.starts_with(char::is_lowercase) {
            continue;
        }
        // What stands behind two spaces is told of it.
        let rest = rest.split("  ").next().unwrap_or("");
        let (args, result) = match rest.split_once(") -> ") {
            Some((args, result)) => {
                // Up to the first space that is in no brackets.
                let mut depth = 0;
                let end = result.find(|c| {
                    depth += i32::from(c == '(') - i32::from(c == ')');
                    c == ' ' && depth == 0
                });
                (args, format!("-> {}", &result[..end.unwrap_or(result.len())]))
            }
            None => (rest.rsplit_once(')').map_or("", |(args, _)| args), String::new()),
        };
        out.push_str(&format!("impl {ty} {{ pub fn {name}({args}) {result}; }}\n"));
    }
    out
}

fn parse(source: &str) -> Vec<Item> {
    let mut out = Vec::new();
    items(&words(source), "", false, &mut out);
    out
}

/// What of `document` is not in `tree` as it stands.
fn differences(document: &str, tree: &[Item]) -> Vec<String> {
    let mut wrong = Vec::new();
    for (name, value) in parse(document).into_iter().chain(parse(&in_comments(document))) {
        let same: Vec<&Item> = tree.iter().filter(|(n, _)| *n == name || n.strip_suffix(name.as_str()).is_some_and(|m| m.ends_with("::"))).collect();
        if same.is_empty() {
            wrong.push(format!("{name}: not in the tree"));
        } else if !same.iter().any(|(_, v)| *v == value) {
            wrong.push(format!("{name}:\n    document: {value}\n    tree:     {}", same[0].1));
        }
    }
    wrong
}

#[test]
fn the_tree_has_the_documents_definitions() {
    let root = crate::root();
    let text = fs::read_to_string(root.join("docs/ARCHITECTURE.md")).unwrap().replace('\r', "");
    let section = text.split_once("### The shared interfaces\n").and_then(|(_, t)| t.split_once("### What tests it")).expect("the section").0;
    let blocks: Vec<&str> = section.split("```rust\n").skip(1).map(|b| b.split("\n```").next().unwrap()).collect();
    assert_eq!(blocks.len(), BLOCKS.len(), "the document has another number of blocks");
    let mut wrong = Vec::new();
    for (mark, folders) in BLOCKS {
        let found: Vec<&&str> = blocks.iter().filter(|b| b.contains(mark)).collect();
        assert_eq!(found.len(), 1, "blocks with {mark:?}");
        let mut sources = Vec::new();
        for folder in *folders {
            rust_files(&root.join(folder), &mut sources).unwrap();
        }
        let tree: Vec<Item> = sources.iter().flat_map(|s| parse(s)).collect();
        wrong.extend(differences(found[0], &tree).into_iter().map(|w| format!("{w}  (in {})", folders.join(", "))));
    }
    assert!(wrong.is_empty(), "{} definitions differ from ARCHITECTURE.md:\n{}", wrong.len(), wrong.join("\n"));
}

#[test]
fn a_change_is_noticed() {
    let document = "pub const N: usize = 4; // four
#[repr(C)] #[derive(Clone, Copy)]
pub struct A { pub x: u32, pub y: [u64; N] } // two
pub struct B { inner: Arc<Inner> }
impl B { pub fn go(&self, size: u32) -> Result<(), abi::Error>; }
pub enum E { One, Two { a: u32 } }
pub trait T: Send { fn f(&self, a: Vec<(u8, u8)>); }
pub mod m { pub const K: u32 = 1; }
//   C::seen(&self) -> &Region what is said of it";
    let tree = "//! Text
use a::b;
mod gui {
    /// Four.
    pub const N: usize = 4;
    #[derive(Clone)]
    #[repr(C)]
    pub struct A {
        pub x: u32,
        /// 'quoted'
        pub y: [u64; N],
        z: u8,
    }
}
pub struct B(u32);
impl B {
    fn own(&self) {}
    pub fn go(&self, _size: u32) -> Result<(), Error> { let _ = '{'; Err(\"}\") }
}
pub enum E { One, Two { a: u32, }, }
pub trait T: Send { fn f(&self, a: Vec<(u8, u8)>) { } }
pub mod m { pub const K: u32 = 1; }
impl C { pub const fn seen(&self) -> &Region { &self.r } }";
    assert_eq!(differences(document, &parse(tree)), [""; 0]);
    for (from, to, name) in [
        ("usize = 4", "usize = 5", "const N"),
        ("pub x: u32", "pub x: i32", "struct A"),
        ("pub x: u32,\n", "", "struct A"),
        ("#[repr(C)]", "", "struct A"),
        ("z: u8", "pub z: u8", "struct A"),
        ("_size: u32", "_size: u64", "B fn go"),
        ("pub fn go", "fn go", "B fn go"),
        ("One, Two", "Two, One", "enum E"),
        ("u8, u8)>)", "u8, u16)>)", "trait T fn f"),
        ("{ } }", "{ } fn g(&self); }", "trait T"),
        ("K: u32 = 1", "K: u32 = 2", "m::const K"),
        ("-> &Region", "-> Region", "C fn seen"),
    ] {
        assert_eq!(tree.matches(from).count(), 1, "{from}");
        let wrong = differences(document, &parse(&tree.replace(from, to)));
        assert!(wrong.iter().any(|w| w.starts_with(&format!("{name}:"))), "{from} to {to}: {wrong:?}");
    }
}
