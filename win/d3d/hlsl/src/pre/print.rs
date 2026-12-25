//! What D3DPreprocess and `fxc /P` give: every token with a blank after it,
//! in the lines where they stood, and `#line` where the count goes wrong.

use super::lex::{LINE_END, Piece};
use super::Pre;
use crate::Input;
use crate::names::{Name, Names, kw};
use crate::report::{Got, Report, Span, Stop, Treat};
use crate::token::{Punct, Tok};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt::Write;

struct Printer {
    text: String,
    /// The line that is being written; None: none yet.
    here: Option<Span>,
    pack: Name,
    /// The last two pieces of a name with `::` in it.
    last: [Tok; 2],
}

/// Not UTF-8 where the source is not.
pub fn print(input: &mut Input, names: &mut Names, report: &mut Report) -> Got<Vec<u8>> {
    let before = report.treat.clone();
    let made = Pre::new(input, names, report).and_then(|mut p| p.printed());
    // The state in which `#pragma warning` left the numbers stands in front.
    let mut all = String::new();
    for (number, treat) in &report.treat {
        let word = match treat {
            Treat::Error => "error",
            Treat::Once => "once",
            Treat::Silent => "disable",
        };
        let _ = writeln!(all, "#pragma warning ({word}:{number})");
    }
    report.treat = before;
    let text = made?;
    if !report.good() {
        return Err(Stop);
    }
    Ok(all.chars().chain(text.chars()).map(|c| c as u8).collect())
}

impl Pre<'_, '_> {
    fn printed(&mut self) -> Got<String> {
        let mut to = Printer { text: String::new(), here: None, pack: kw::EMPTY, last: [Tok::End; 2] };
        loop {
            let p = self.next()?;
            self.marks.clear();
            if p.tok == Tok::End {
                return Ok(to.text);
            }
            to.move_to(p.at, &self.report.files);
            if p.tok != LINE_END {
                to.pack(self.pack, self.names);
            }
            to.piece(p, self.names);
            if to.text.len() > super::BYTES {
                return Err(self.too_much(p.at));
            }
        }
    }
}

impl Printer {
    /// Makes `at` the line that is being written.
    fn move_to(&mut self, at: Span, files: &[String]) {
        let name = match self.here {
            Some(h) if (h.file, h.line) == (at.file, at.line) => return,
            Some(h) if h.file == at.file => {
                self.text.push('\n');
                if at.line != h.line.wrapping_add(1) {
                    let _ = writeln!(self.text, "#line {}", at.line);
                }
                None
            }
            Some(_) => {
                self.text.push('\n');
                files.get(usize::from(at.file))
            }
            None => files.get(usize::from(at.file)),
        };
        if let Some(name) = name {
            // The name is text of its own; the rest is bytes that look like characters.
            let bytes: String = name.replace('\\', "\\\\").bytes().map(char::from).collect();
            let _ = writeln!(self.text, "#line {} \"{bytes}\"", at.line);
        }
        self.here = Some(at);
    }

    fn next_line(&mut self) {
        self.text.push('\n');
        if let Some(h) = &mut self.here {
            h.line = h.line.wrapping_add(1);
        }
    }

    fn pack(&mut self, now: Name, names: &Names) {
        if self.pack != now {
            self.pack = now;
            if now != kw::EMPTY {
                self.text.push_str(&format!("#pragma pack_matrix({})", names.str(now)));
                self.next_line();
            }
        }
    }

    fn piece(&mut self, p: Piece, names: &Names) {
        if p.tok == LINE_END {
            self.next_line();
        } else {
            // `S::f`, if there are no blanks in it, is one token here.
            let word = matches!(p.tok, Tok::Name(_) | Tok::Int(..));
            let (before, colons) = (self.last[0], Tok::Punct(Punct::DoubleColon));
            if !p.space && word && self.last[1] == colons && matches!(before, Tok::Name(_)) {
                self.text.truncate(self.text.len() - " :: ".len());
                self.text.push_str("::");
            }
            self.last = [self.last[1], if p.space && p.tok == colons { Tok::End } else { p.tok }];
            p.write(names, &mut self.text);
            self.text.push(' ');
        }
    }
}
