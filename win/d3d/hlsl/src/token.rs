//! What the preprocessor gives the parser.

use crate::names::Name;
use crate::report::Span;

/// A number's suffix.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Suffix { None, Unsigned, Half, Float, Double } // U; H; F; L (of a float; of a whole number L means nothing)

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Tok {
    /// Names and keywords alike (`names::kw`).
    Name(Name),
    Int(u32, Suffix),
    Float(f64, Suffix),
    /// Between quotation marks, unescaped.
    Text(Name),
    Punct(Punct),
    End,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Punct {
    OpenParen, CloseParen, OpenBrace, CloseBrace, OpenSquare, CloseSquare, Semicolon, Comma, Colon, DoubleColon, Dot, Question,
    Plus, Minus, Star, Slash, Percent, PlusPlus, MinusMinus, Not, Tilde, And, Or, Caret, AndAnd, OrOr,
    Less, Greater, LessEqual, GreaterEqual, EqualEqual, NotEqual, ShiftLeft, ShiftRight,
    Equal, PlusEqual, MinusEqual, StarEqual, SlashEqual, PercentEqual, AndEqual, OrEqual, CaretEqual, ShiftLeftEqual, ShiftRightEqual,
    /// Only the preprocessor sees these (`#`, `##`, `#@`, `\`), or any other character.
    Hash, HashHash, HashAt, Other(char),
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Token { pub at: Span, pub tok: Tok }
