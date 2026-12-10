//! The Calculator's layout, in client coordinates (the window does not
//! change size).
//!
//! The compositor's test scene includes this file too (`#[path]`), to
//! click keys.
//!
//! OpOS's own arrangement: the functions down the left, the operators
//! down the right with = at the bottom, the digits between them.
//!
//! ```text
//!   √x   C    CE   ⌫    ÷
//!   x²   7    8    9    ×
//!   1/x  4    5    6    –
//!   %    1    2    3    +
//!   ±    0 (wide)  .    =
//! ```

/// The client area.
pub const CLIENT: (i32, i32) = (338, 414);
pub const PAD: i32 = 12;
/// The expression line.
pub const EXPRESSION: [i32; 4] = [PAD + 4, 10, CLIENT.0 - PAD - 4, 34];
/// The number.
pub const DISPLAY: [i32; 4] = [PAD + 4, 34, CLIENT.0 - PAD - 4, 96];
pub const GRID_TOP: i32 = 108;
pub const KEY_W: i32 = 58;
pub const KEY_H: i32 = 54;
pub const GAP: i32 = 6;
pub const RADIUS: u32 = 6;

/// What a key looks like.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Digit,
    Function,
    Operator,
    Equals,
}

/// The keys: label, column, row, columns wide, kind. "root" and "back"
/// are drawn as symbols (Op Sans has no √ or ⌫).
pub const KEYS: [(&str, i32, i32, i32, Kind); 24] = [
    ("root", 0, 0, 1, Kind::Function),
    ("C", 1, 0, 1, Kind::Function),
    ("CE", 2, 0, 1, Kind::Function),
    ("back", 3, 0, 1, Kind::Function),
    ("\u{f7}", 4, 0, 1, Kind::Operator),
    ("x\u{b2}", 0, 1, 1, Kind::Function),
    ("7", 1, 1, 1, Kind::Digit),
    ("8", 2, 1, 1, Kind::Digit),
    ("9", 3, 1, 1, Kind::Digit),
    ("\u{d7}", 4, 1, 1, Kind::Operator),
    ("1/x", 0, 2, 1, Kind::Function),
    ("4", 1, 2, 1, Kind::Digit),
    ("5", 2, 2, 1, Kind::Digit),
    ("6", 3, 2, 1, Kind::Digit),
    ("\u{2013}", 4, 2, 1, Kind::Operator),
    ("%", 0, 3, 1, Kind::Function),
    ("1", 1, 3, 1, Kind::Digit),
    ("2", 2, 3, 1, Kind::Digit),
    ("3", 3, 3, 1, Kind::Digit),
    ("+", 4, 3, 1, Kind::Operator),
    ("\u{b1}", 0, 4, 1, Kind::Function),
    ("0", 1, 4, 2, Kind::Digit),
    (".", 3, 4, 1, Kind::Digit),
    ("=", 4, 4, 1, Kind::Equals),
];

/// Key `i`'s rectangle.
pub fn key_rect(i: usize) -> [i32; 4] {
    let (_, col, row, span, _) = KEYS[i];
    let x = PAD + col * (KEY_W + GAP);
    let y = GRID_TOP + row * (KEY_H + GAP);
    [x, y, x + span * KEY_W + (span - 1) * GAP, y + KEY_H]
}

/// The key labelled `label`.
#[allow(dead_code)] // the compositor's test scene uses it
pub fn key_index(label: &str) -> Option<usize> {
    KEYS.iter().position(|k| k.0 == label)
}

/// The key at (x, y), if any.
pub fn key_at(x: i32, y: i32) -> Option<usize> {
    (0..KEYS.len()).find(|&i| {
        let r = key_rect(i);
        x >= r[0] && x < r[2] && y >= r[1] && y < r[3]
    })
}
