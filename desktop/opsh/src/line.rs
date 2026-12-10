//! A command line taken apart: `%NAME%` replaced by the variable's value,
//! then words (double quotes group them and are kept in the word's raw
//! text), the pipe `|` between commands, and each command's redirections:
//! `< file`, `> file`, `>> file`, `2> file`, `2>> file` and `2>&1`.

use alloc::string::String;
use alloc::vec::Vec;

#[derive(Clone, Debug, PartialEq)]
pub struct Word {
    /// The word without its quotes.
    pub text: String,
    /// The word as typed.
    pub raw: String,
}

/// Where a standard handle goes instead of the shell's own.
#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    File { path: String, append: bool },
    /// Standard error to wherever standard output goes (`2>&1`).
    Output,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Command {
    pub words: Vec<Word>,
    pub input: Option<String>,
    pub output: Option<Target>,
    pub error: Option<Target>,
}

/// `%NAME%` replaced by variable NAME's value (`lookup`); left as it is
/// when there is no such variable, as cmd does at its prompt. `%%` is a
/// single `%`.
pub fn expand(line: &str, lookup: impl Fn(&str) -> Option<String>) -> String {
    let mut out = String::new();
    let mut rest = line;
    while let Some(i) = rest.find('%') {
        out.push_str(&rest[..i]);
        let after = &rest[i + 1..];
        if let Some(stripped) = after.strip_prefix('%') {
            out.push('%');
            rest = stripped;
            continue;
        }
        match after.find('%') {
            Some(j) if j > 0 && !after[..j].contains([' ', '\t']) => {
                let name = &after[..j];
                match lookup(name) {
                    Some(v) => out.push_str(&v),
                    None => {
                        out.push('%');
                        out.push_str(name);
                        out.push('%');
                    }
                }
                rest = &after[j + 1..];
            }
            _ => {
                out.push('%');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

#[derive(Debug, PartialEq)]
enum Token {
    Word(Word),
    Pipe,
    In,
    Out { fd: u8, append: bool },
    ErrToOut,
}

fn tokens(line: &str) -> Vec<Token> {
    let mut out = Vec::new();
    let cs: Vec<char> = line.chars().collect();
    let mut i = 0;
    let mut word: Option<Word> = None;
    let mut quoted = false;
    let flush = |w: &mut Option<Word>, out: &mut Vec<Token>| {
        if let Some(w) = w.take() {
            out.push(Token::Word(w));
        }
    };
    while i < cs.len() {
        let c = cs[i];
        if quoted {
            let w = word.get_or_insert_with(|| Word { text: String::new(), raw: String::new() });
            w.raw.push(c);
            if c == '"' {
                quoted = false;
            } else {
                w.text.push(c);
            }
            i += 1;
            continue;
        }
        match c {
            ' ' | '\t' | '\r' | '\n' => flush(&mut word, &mut out),
            '|' => {
                flush(&mut word, &mut out);
                out.push(Token::Pipe);
            }
            '<' => {
                flush(&mut word, &mut out);
                out.push(Token::In);
            }
            '>' => {
                // `2>` when the 2 stands alone before it.
                let fd = match &word {
                    Some(w) if w.raw == "2" || w.raw == "1" => {
                        let fd = if w.raw == "2" { 2 } else { 1 };
                        word = None;
                        fd
                    }
                    _ => {
                        flush(&mut word, &mut out);
                        1
                    }
                };
                if fd == 2 && cs.get(i + 1) == Some(&'&') && cs.get(i + 2) == Some(&'1') {
                    out.push(Token::ErrToOut);
                    i += 3;
                    continue;
                }
                let append = cs.get(i + 1) == Some(&'>');
                out.push(Token::Out { fd, append });
                if append {
                    i += 1;
                }
            }
            _ => {
                let w = word.get_or_insert_with(|| Word { text: String::new(), raw: String::new() });
                w.raw.push(c);
                if c == '"' {
                    quoted = true;
                } else {
                    w.text.push(c);
                }
            }
        }
        i += 1;
    }
    flush(&mut word, &mut out);
    out
}

/// The commands of a pipeline, or what is wrong with it.
pub fn parse(line: &str) -> Result<Vec<Command>, &'static str> {
    let mut cmds = Vec::new();
    let mut cur = Command::default();
    let mut ts = tokens(line).into_iter().peekable();
    while let Some(t) = ts.next() {
        match t {
            Token::Word(w) => cur.words.push(w),
            Token::Pipe => {
                if cur.words.is_empty() {
                    return Err("a pipe needs a command on each side");
                }
                cmds.push(core::mem::take(&mut cur));
            }
            Token::ErrToOut => cur.error = Some(Target::Output),
            Token::In | Token::Out { .. } => {
                let Some(Token::Word(path)) = ts.next() else {
                    return Err("a redirection needs a file name");
                };
                let path = path.text;
                match t {
                    Token::In => cur.input = Some(path),
                    Token::Out { fd: 2, append } => cur.error = Some(Target::File { path, append }),
                    Token::Out { append, .. } => cur.output = Some(Target::File { path, append }),
                    _ => unreachable!(),
                }
            }
        }
    }
    if cur.words.is_empty() {
        if !cmds.is_empty() {
            return Err("a pipe needs a command on each side");
        }
        if cur.input.is_some() || cur.output.is_some() || cur.error.is_some() {
            return Err("a redirection needs a command");
        }
    } else {
        cmds.push(cur);
    }
    Ok(cmds)
}

/// A command line for CreateProcess: each word quoted if it has spaces
/// (or is empty), backslashes before a quote doubled.
pub fn command_line(words: &[Word]) -> String {
    let mut s = String::new();
    for (i, w) in words.iter().enumerate() {
        if i > 0 {
            s.push(' ');
        }
        let t = &w.text;
        if !t.is_empty() && !t.contains([' ', '\t', '"']) {
            s.push_str(t);
            continue;
        }
        s.push('"');
        let mut slashes = 0;
        for c in t.chars() {
            match c {
                '\\' => slashes += 1,
                '"' => {
                    s.extend(core::iter::repeat_n('\\', slashes * 2 + 1));
                    s.push('"');
                    slashes = 0;
                    continue;
                }
                _ => {}
            }
            if c != '\\' {
                s.extend(core::iter::repeat_n('\\', slashes));
                slashes = 0;
                s.push(c);
            }
        }
        s.extend(core::iter::repeat_n('\\', slashes * 2));
        s.push('"');
    }
    s
}
