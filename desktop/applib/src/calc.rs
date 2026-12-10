//! The Calculator's standard mode: what each key does to the number shown
//! and to the expression line above it.
//!
//! The rules (OpOS's own, close to a pocket calculator's):
//!
//! * **Left to right.** An operator works on the result so far, without
//!   precedence: 2 + 3 × 4 = 20. Pressing operators in a row keeps the
//!   last one.
//! * **=** finishes the operation; pressed again it repeats the last
//!   operator and operand (2 + 3 = = gives 8). With an operator and no new
//!   number, the number shown is both operands (5 + = gives 10).
//! * **Functions** (1/x, x², √x, ±) work on the number shown at once, and
//!   their result is the next operand: 5 + √9 = gives 8. The expression
//!   line writes them out: `5 + sqrt(9)`, `sqr(3)`, `1/(4)`, `negate(2)`,
//!   nested as pressed.
//! * **%**: after + or − it is that percentage of the first operand
//!   (200 + 10 % gives 200 + 20); otherwise it divides by 100.
//! * **±** while typing changes the sign of what is typed.
//! * **C** clears everything; **CE** sets the number shown to 0 and keeps
//!   the operation; **⌫** removes the last typed character (after a
//!   result it clears the expression line).
//! * **Typing** takes up to 16 digits (a leading 0 before the point does
//!   not count) and one point.
//! * **Errors** (dividing by zero, 0 ÷ 0, the root of a negative number,
//!   beyond 10^10000) show a message; a digit, the point, C, CE or ⌫
//!   start again, other keys do nothing.
//! * **Copy** gives the number shown without thousands separators;
//!   **paste** takes a number (see [`Dec::parse`]) as the next operand,
//!   and anything else changes nothing.
//!
//! The arithmetic is [`crate::decimal`]'s: 32 significant digits inside,
//! 16 shown.

use crate::decimal::{DISPLAY_DIGITS, Dec, Error};
use alloc::format;
use alloc::string::String;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    Add,
    Sub,
    Mul,
    Div,
}

impl Op {
    /// The operator as the display writes it (Op Sans has × and ÷; the
    /// minus is an en dash).
    pub fn symbol(self) -> &'static str {
        match self {
            Op::Add => "+",
            Op::Sub => "\u{2013}",
            Op::Mul => "\u{d7}",
            Op::Div => "\u{f7}",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Digit(u8),
    Point,
    Op(Op),
    Equals,
    Percent,
    Negate,
    Reciprocal,
    Square,
    Root,
    Clear,
    ClearEntry,
    Back,
}

/// Digits one number can be typed with.
pub const MAX_TYPED: usize = 16;

/// The key a typed character stands for (WM_CHAR): digits, `.` and `,`,
/// `+ - * x /`, `=` and Enter, `%`, `@` (square root), `r` (1/x), `q`
/// (x²), Backspace and Escape (C). Delete (CE) and F9 (±) are keys, not
/// characters.
pub fn key_for_char(c: char) -> Option<Key> {
    Some(match c {
        '0'..='9' => Key::Digit(c as u8 - b'0'),
        '.' | ',' => Key::Point,
        '+' => Key::Op(Op::Add),
        '-' => Key::Op(Op::Sub),
        '*' | 'x' | 'X' => Key::Op(Op::Mul),
        '/' => Key::Op(Op::Div),
        '=' | '\r' | '\n' => Key::Equals,
        '%' => Key::Percent,
        '@' => Key::Root,
        'r' | 'R' => Key::Reciprocal,
        'q' | 'Q' => Key::Square,
        '\u{8}' => Key::Back,
        '\u{1b}' => Key::Clear,
        _ => return None,
    })
}

/// What an error shows.
pub fn message(e: Error) -> &'static str {
    match e {
        Error::DivideByZero => "Cannot divide by zero",
        Error::Undefined => "Result is undefined",
        Error::Invalid => "Invalid input",
        Error::Overflow => "Overflow",
    }
}

/// A plain number's digits before the point grouped by threes with
/// commas ("-1234567.5" is "-1,234,567.5"); a number with an exponent is
/// left alone.
pub fn group(s: &str) -> String {
    if s.contains('e') {
        return String::from(s);
    }
    let (sign, rest) = s.strip_prefix('-').map_or(("", s), |r| ("-", r));
    let (int, frac) = match rest.find('.') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, ""),
    };
    let mut out = String::from(sign);
    for (i, c) in int.chars().enumerate() {
        if i > 0 && (int.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out.push_str(frac);
    out
}

/// A number as the display and the expression line write it.
fn shown(d: &Dec) -> String {
    group(&d.text(DISPLAY_DIGITS))
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Entry {
    /// What is being typed ("-12.50").
    Typed(String),
    /// A result, or a function's.
    Value(Dec),
}

/// The Calculator's state.
#[derive(Clone, Debug)]
pub struct Calc {
    /// The first operand of `op`.
    acc: Dec,
    op: Option<Op>,
    entry: Entry,
    /// The entry was typed or made after the last operator or =: it is the
    /// next operand.
    fresh: bool,
    /// How a function made the entry ("sqrt(9)"), for the expression line.
    made: Option<String>,
    /// The operator and second operand = repeats.
    last: Option<(Op, Dec)>,
    expr: String,
    error: Option<Error>,
}

impl Default for Calc {
    fn default() -> Self {
        Calc::new()
    }
}

impl Calc {
    pub fn new() -> Calc {
        Calc { acc: Dec::ZERO, op: None, entry: Entry::Typed(String::from("0")), fresh: false, made: None, last: None, expr: String::new(), error: None }
    }

    /// The number shown (thousands grouped), or the error's message.
    pub fn display(&self) -> String {
        if let Some(e) = self.error {
            return String::from(message(e));
        }
        match &self.entry {
            Entry::Typed(s) => group(s),
            Entry::Value(d) => shown(d),
        }
    }

    /// The line above the number: the operation so far.
    pub fn expression(&self) -> &str {
        &self.expr
    }

    pub fn error(&self) -> Option<Error> {
        self.error
    }

    /// The value of the number shown (all of its digits).
    pub fn value(&self) -> Dec {
        match &self.entry {
            Entry::Typed(s) => Dec::parse(s).unwrap_or(Dec::ZERO),
            Entry::Value(d) => *d,
        }
    }

    /// What Copy puts on the clipboard: the number shown without
    /// separators (none for an error).
    pub fn copy_text(&self) -> Option<String> {
        if self.error.is_some() {
            return None;
        }
        Some(match &self.entry {
            Entry::Typed(s) => String::from(s.strip_suffix('.').unwrap_or(s)),
            Entry::Value(d) => d.text(DISPLAY_DIGITS),
        })
    }

    /// Paste: `text` as the next operand, if it is a number.
    pub fn paste(&mut self, text: &str) -> bool {
        let Some(d) = Dec::parse(text.trim()) else { return false };
        if self.error.is_some() {
            *self = Calc::new();
        }
        self.entry = Entry::Value(d);
        self.fresh = true;
        self.made = None;
        if self.op.is_none() {
            self.expr.clear();
        } else {
            self.refresh_expr();
        }
        true
    }

    pub fn press(&mut self, k: Key) {
        if self.error.is_some() {
            match k {
                Key::Digit(_) | Key::Point => *self = Calc::new(),
                Key::Clear | Key::ClearEntry | Key::Back => {
                    *self = Calc::new();
                    return;
                }
                _ => return,
            }
        }
        match k {
            Key::Digit(d) => self.digit(d),
            Key::Point => {
                let s = self.typing();
                if !s.contains('.') {
                    s.push('.');
                }
            }
            Key::Op(o) => self.operator(o),
            Key::Equals => self.equals(),
            Key::Percent => self.percent(),
            Key::Negate => self.negate(),
            Key::Reciprocal | Key::Square | Key::Root => self.function(k),
            Key::Clear => *self = Calc::new(),
            Key::ClearEntry => {
                self.entry = Entry::Typed(String::from("0"));
                self.fresh = true;
                self.made = None;
                if self.op.is_none() {
                    self.expr.clear();
                } else {
                    self.refresh_expr();
                }
            }
            Key::Back => self.back(),
        }
    }

    /// The text being typed: a new number unless one is being typed.
    fn typing(&mut self) -> &mut String {
        if !(self.fresh && matches!(self.entry, Entry::Typed(_))) {
            self.entry = Entry::Typed(String::from("0"));
            self.fresh = true;
            self.made = None;
            if self.op.is_none() {
                self.expr.clear();
            } else {
                self.refresh_expr();
            }
        }
        match &mut self.entry {
            Entry::Typed(s) => s,
            Entry::Value(_) => unreachable!(),
        }
    }

    fn digit(&mut self, d: u8) {
        let s = self.typing();
        let body = s.strip_prefix('-').unwrap_or(s);
        let mut count = body.bytes().filter(u8::is_ascii_digit).count();
        if body.starts_with('0') {
            count -= 1;
        }
        if count >= MAX_TYPED {
            return;
        }
        let c = char::from(b'0' + d);
        match s.as_str() {
            "0" => *s = String::from(c),
            "-0" => *s = format!("-{c}"),
            _ => s.push(c),
        }
    }

    fn fail(&mut self, e: Error) {
        self.error = Some(e);
        self.op = None;
        self.last = None;
        self.made = None;
    }

    /// The expression line while an operation waits for its second
    /// operand: the first, the operator, and a function's text.
    fn refresh_expr(&mut self) {
        self.expr = match self.op {
            Some(o) => match &self.made {
                Some(m) => format!("{} {} {m}", shown(&self.acc), o.symbol()),
                None => format!("{} {}", shown(&self.acc), o.symbol()),
            },
            None => self.made.clone().unwrap_or_default(),
        };
    }

    fn apply(a: Dec, o: Op, b: Dec) -> Result<Dec, Error> {
        match o {
            Op::Add => a.add(b),
            Op::Sub => a.sub(b),
            Op::Mul => a.mul(b),
            Op::Div => a.div(b),
        }
    }

    fn operator(&mut self, o: Op) {
        let x = self.value();
        match self.op {
            Some(p) if self.fresh => match Calc::apply(self.acc, p, x) {
                Ok(r) => self.acc = r,
                Err(e) => {
                    self.expr = format!("{} {} {} =", shown(&self.acc), p.symbol(), self.made.take().unwrap_or_else(|| shown(&x)));
                    return self.fail(e);
                }
            },
            Some(_) => {}
            None => self.acc = x,
        }
        self.op = Some(o);
        self.entry = Entry::Value(self.acc);
        self.fresh = false;
        self.made = None;
        self.refresh_expr();
    }

    fn equals(&mut self) {
        let x = self.value();
        let (left, o, right, right_text) = if let Some(o) = self.op {
            let right = if self.fresh { x } else { self.acc };
            let text = self.made.take().unwrap_or_else(|| shown(&right));
            (self.acc, o, right, text)
        } else if let Some((o, right)) = self.last {
            (x, o, right, shown(&right))
        } else {
            self.expr = format!("{} =", self.made.take().unwrap_or_else(|| shown(&x)));
            self.entry = Entry::Value(x);
            self.fresh = false;
            return;
        };
        self.expr = format!("{} {} {right_text} =", shown(&left), o.symbol());
        match Calc::apply(left, o, right) {
            Ok(r) => {
                self.op = None;
                self.last = Some((o, right));
                self.entry = Entry::Value(r);
                self.fresh = false;
                self.made = None;
            }
            Err(e) => self.fail(e),
        }
    }

    fn percent(&mut self) {
        let x = self.value();
        let r = match self.op {
            Some(Op::Add | Op::Sub) => self.acc.mul(x).and_then(|v| v.div(Dec::HUNDRED)),
            _ => x.div(Dec::HUNDRED),
        };
        match r {
            Ok(v) => {
                self.entry = Entry::Value(v);
                self.fresh = true;
                self.made = Some(shown(&v));
                self.refresh_expr();
            }
            Err(e) => self.fail(e),
        }
    }

    fn negate(&mut self) {
        if self.fresh {
            if let Entry::Typed(s) = &mut self.entry {
                if let Some(r) = s.strip_prefix('-') {
                    *s = String::from(r);
                } else if s != "0" {
                    s.insert(0, '-');
                }
                return;
            }
        }
        let x = self.value();
        let inner = self.made.take().unwrap_or_else(|| shown(&x));
        self.made = Some(format!("negate({inner})"));
        self.entry = Entry::Value(x.neg());
        self.fresh = true;
        self.refresh_expr();
    }

    fn function(&mut self, k: Key) {
        let x = self.value();
        let inner = self.made.take().unwrap_or_else(|| shown(&x));
        let (r, text) = match k {
            Key::Reciprocal => (Dec::ONE.div(x), format!("1/({inner})")),
            Key::Square => (x.mul(x), format!("sqr({inner})")),
            _ => (x.sqrt(), format!("sqrt({inner})")),
        };
        self.made = Some(text);
        self.refresh_expr();
        match r {
            Ok(v) => {
                self.entry = Entry::Value(v);
                self.fresh = true;
            }
            Err(e) => self.fail(e),
        }
    }

    fn back(&mut self) {
        if self.fresh {
            if let Entry::Typed(s) = &mut self.entry {
                s.pop();
                if s.is_empty() || s == "-" {
                    *s = String::from("0");
                }
                return;
            }
        }
        if self.op.is_none() {
            self.expr.clear();
        }
    }
}
