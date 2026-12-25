//! An assembler for the tests: reads what the crate's listing writes (the
//! syntax of Microsoft's own) and gives the words.

use opos_sm3::{Model, Op, Shape, Usage};

const NONE: u32 = 0xe4 << 16;

struct Writer {
    pixel: bool,
    model: Model,
    words: Vec<u32>,
}

/// Direct3D's number of a kind of register, and the register's.
fn register(w: &Writer, name: &str) -> (u32, u32) {
    let old = !w.pixel && w.model < 0x30;
    let fixed = [("oPos", 4, 0), ("oFog", 4, 1), ("oPts", 4, 2), ("vPos", 17, 0), ("vFace", 17, 1), ("oDepth", 9, 0), ("aL", 15, 0)];
    if let Some(f) = fixed.iter().find(|f| f.0 == name) {
        return (f.1, f.2);
    }
    let digits = name.find(|c: char| c.is_ascii_digit()).unwrap_or(name.len());
    let (kind, number) = name.split_at(digits);
    let file = match kind {
        "r" => 0,
        "v" => 1,
        "c" => 2,
        "a" | "t" => 3,
        "oD" => 5,
        "oT" if old => 6,
        "o" => 6,
        "i" => 7,
        "oC" => 8,
        "s" => 10,
        "b" => 14,
        "l" => 18,
        "p" => 19,
        _ => panic!("no register {name}"),
    };
    (file, if number.is_empty() { 0 } else { number.parse().unwrap() })
}

fn part(c: char) -> u32 {
    match c {
        'x' | 'r' => 0,
        'y' | 'g' => 1,
        'z' | 'b' => 2,
        'w' | 'a' => 3,
        _ => panic!("no component {c}"),
    }
}

fn swizzle(s: &str) -> u32 {
    let parts: Vec<u32> = s.chars().map(part).collect();
    (0..4).map(|i| parts[i.min(parts.len() - 1)] << (2 * i)).sum::<u32>() << 16
}

fn token(file: u32, number: u32) -> u32 {
    1 << 31 | (file & 7) << 28 | (file & 0x18) << 8 | number
}

impl Writer {
    /// `c[a0.x + 5]`, `r0`: words of the register and, addressed, the second.
    fn place(&self, s: &str) -> (u32, Option<u32>) {
        let Some((kind, rest)) = s.split_once('[') else {
            let (file, number) = register(self, s);
            return (token(file, number), None);
        };
        let (mut by, mut number) = (None, 0);
        for part in rest.trim_end_matches(']').split('+').map(str::trim) {
            match part.parse::<u32>() {
                Ok(n) => number += n,
                Err(_) => {
                    let (r, c) = part.split_once('.').unwrap_or((part, "xyzw"));
                    let (file, n) = register(self, r);
                    by = Some(token(file, n) | swizzle(c));
                }
            }
        }
        (token(register(self, kind).0, number) | 1 << 13, by.filter(|_| self.model >= 0x20))
    }

    fn dst(&mut self, s: &str, modifiers: u32) {
        let (place, mask) = match s.rsplit_once('.').filter(|(_, m)| !m.contains(']')) {
            Some((p, m)) => (p, m.chars().map(|c| 1 << part(c)).sum()),
            None => (s, 15),
        };
        let (word, by) = self.place(place);
        self.words.push(word | mask << 16 | modifiers);
        self.words.extend(by);
    }

    fn src(&mut self, s: &str) {
        let (mut s, mut negative, mut modifier) = (s, false, 0);
        if let Some(rest) = s.strip_prefix("1-") {
            (s, modifier) = (rest, 6);
        } else if let Some(rest) = s.strip_prefix('-') {
            (s, negative) = (rest, true);
        } else if let Some(rest) = s.strip_prefix('!') {
            (s, modifier) = (rest, 13);
        }
        let (place, parts) = match s.rsplit_once('.').filter(|(_, m)| !m.contains(']')) {
            Some((p, m)) => (p, swizzle(m)),
            None => (s, NONE),
        };
        let mut place = place;
        for (name, code) in [("_bias", 2), ("_bx2", 4), ("_x2", 7), ("_dz", 9), ("_dw", 10), ("_abs", 11)] {
            if let Some(p) = place.strip_suffix(name) {
                (place, modifier) = (p, code);
            }
        }
        let (word, by) = self.place(place);
        self.words.push(word | parts | (modifier + u32::from(negative)) << 24);
        self.words.extend(by);
    }

    fn line(&mut self, line: &str) {
        let (line, mut first) = line.strip_prefix("+ ").map_or((line, 0), |l| (l, 1 << 30));
        let (predicate, line) = match line.strip_prefix('(') {
            Some(l) => l.split_once(") ").map(|(p, l)| (Some(p), l)).unwrap(),
            None => (None, line),
        };
        let (name, operands) = line.split_once(' ').unwrap_or((line, ""));
        let operands: Vec<&str> = operands.split(',').map(str::trim).filter(|o| !o.is_empty()).collect();
        let start = self.words.len();
        self.words.push(0);
        let mut parts = name.split('_');
        let base = parts.next().unwrap();
        let mut modifiers = 0;
        let mut declared = None;
        for p in parts {
            let compared = ["gt", "eq", "ge", "lt", "ne", "le"].iter().position(|c| *c == p);
            match p {
                "sat" => modifiers |= 1 << 20,
                "pp" => modifiers |= 2 << 20,
                "centroid" => modifiers |= 4 << 20,
                "x2" => modifiers |= 1 << 24,
                "x4" => modifiers |= 2 << 24,
                "x8" => modifiers |= 3 << 24,
                "d2" => modifiers |= 15 << 24,
                "d4" => modifiers |= 14 << 24,
                "d8" => modifiers |= 13 << 24,
                _ if compared.is_some() => first |= (compared.unwrap() as u32 + 1) << 16,
                _ => declared = Some(p),
            }
        }
        let op = match base {
            "tex" | "texld" => Op::Tex,
            "texldp" | "texldb" => {
                first |= if base == "texldp" { 1 << 16 } else { 2 << 16 };
                Op::Tex
            }
            "texcrd" => Op::TexCoord,
            "if" if first >> 16 & 7 != 0 => Op::IfC,
            "break" if first >> 16 & 7 != 0 => Op::BreakC,
            "breakp" => Op::BreakP,
            _ => *Op::ALL.iter().find(|o| o.name() == base).unwrap_or_else(|| panic!("no instruction {name}")),
        };
        if op == Op::Dcl {
            let what = declared.unwrap_or("");
            let word = Shape::ALL.iter().find(|s| s.name() == what).map(|s| (*s as u32) << 27);
            let digits = what.find(|c: char| c.is_ascii_digit()).unwrap_or(what.len());
            let usage = Usage::ALL.iter().find(|u| u.name() == &what[..digits]).map_or(0, |u| *u as u32);
            self.words.push(1 << 31 | word.unwrap_or_else(|| usage | what[digits..].parse().unwrap_or(0) << 16));
        }
        let (writes, _) = op.form(self.model);
        let numbers = matches!(op, Op::Def | Op::DefI | Op::DefB);
        for (n, o) in operands.iter().enumerate() {
            match n {
                0 if writes => {
                    self.dst(o, modifiers);
                    if let Some(p) = predicate {
                        self.src(p);
                        first |= 1 << 28;
                    }
                }
                _ if numbers => self.words.push(match op {
                    Op::Def => o.parse::<f32>().unwrap().to_bits(),
                    Op::DefI => o.parse::<i32>().unwrap() as u32,
                    _ => u32::from(*o == "true"),
                }),
                _ => self.src(o),
            }
        }
        let length = if self.model >= 0x20 { (self.words.len() - start - 1) as u32 } else { 0 };
        self.words[start] = op as u32 | first | length << 24;
    }
}

pub fn assemble(text: &str) -> Vec<u32> {
    let mut lines = text.lines().map(|l| l.split("//").next().unwrap().trim()).filter(|l| !l.is_empty());
    let version: Vec<&str> = lines.next().unwrap().split('_').collect();
    let (major, minor): (u32, u32) = (version[1].parse().unwrap(), if version[2] == "x" { 1 } else { version[2].parse().unwrap() });
    let pixel = version[0] == "ps";
    let mut w = Writer { pixel, model: (major << 4 | minor) as u8, words: vec![(if pixel { 0xffff } else { 0xfffe }) << 16 | major << 8 | minor] };
    lines.for_each(|l| w.line(l));
    w.words.push(0xffff);
    w.words
}
