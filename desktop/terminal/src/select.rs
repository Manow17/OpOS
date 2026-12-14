//! A selection of the console's text, in buffer coordinates (column, row),
//! so that it stays on its text while the wheel scrolls the view.
//!
//! * A selection runs from where it was started (`anchor`) to where it was
//!   taken (`end`): along the lines, as text is read (a linear selection),
//!   or, with Alt held while dragging, as a block of whole columns.
//! * Its text is each row's part, without the spaces at the end of the
//!   row's part, the rows joined by CR LF (as Windows's console copies).
//! * A word, for a double click, is a run of characters that are neither
//!   spaces nor the delimiters Windows Terminal stops at.

use alloc::vec::Vec;

/// A cell of the buffer: column, row.
pub type Pos = (i32, i32);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Selection {
    pub anchor: Pos,
    pub end: Pos,
    /// A block of whole columns (Alt), not text along the lines.
    pub block: bool,
}

/// What ends a word besides spaces.
const DELIMITERS: &str = "/\\()\"'-.,:;<>~!@#$%^&*|+=[]{}?\u{2502}";

impl Selection {
    pub fn at(p: Pos) -> Selection {
        Selection { anchor: p, end: p, block: false }
    }

    /// The first and last cell in reading order.
    fn ends(&self) -> (Pos, Pos) {
        let (a, b) = (self.anchor, self.end);
        if (a.1, a.0) <= (b.1, b.0) { (a, b) } else { (b, a) }
    }

    /// The first and last row.
    pub fn rows(&self) -> (i32, i32) {
        (self.anchor.1.min(self.end.1), self.anchor.1.max(self.end.1))
    }

    /// The columns of row `y` it holds, both ends included (none: `None`),
    /// in a buffer `width` columns wide.
    pub fn columns(&self, y: i32, width: i32) -> Option<(i32, i32)> {
        let (top, bottom) = self.rows();
        if y < top || y > bottom {
            return None;
        }
        if self.block {
            return Some((self.anchor.0.min(self.end.0), self.anchor.0.max(self.end.0)));
        }
        let (s, e) = self.ends();
        let x0 = if y == s.1 { s.0 } else { 0 };
        let x1 = if y == e.1 { e.0 } else { width - 1 };
        Some((x0, x1))
    }

    pub fn contains(&self, (x, y): Pos, width: i32) -> bool {
        self.columns(y, width).is_some_and(|(x0, x1)| x >= x0 && x <= x1)
    }
}

/// The text of `rows` (each the characters of its selected columns, in
/// order), as copied: spaces at the end of each row dropped, CR LF
/// between rows.
pub fn text(rows: &[Vec<u16>]) -> Vec<u16> {
    let mut out = Vec::new();
    for (i, r) in rows.iter().enumerate() {
        if i > 0 {
            out.extend_from_slice(&[0x0D, 0x0A]);
        }
        let n = r.iter().rposition(|&c| c != 0x20 && c != 0).map_or(0, |k| k + 1);
        out.extend(r[..n].iter().map(|&c| if c == 0 { 0x20 } else { c }));
    }
    out
}

fn in_word(c: u16) -> bool {
    c != 0x20 && c != 0 && !char::from_u32(u32::from(c)).is_some_and(|ch| DELIMITERS.contains(ch))
}

/// The word around column `x` of `row` (the row's cells' characters):
/// its first and last column; the cell alone if it is not in a word.
pub fn word(row: &[u16], x: usize) -> (usize, usize) {
    if x >= row.len() || !in_word(row[x]) {
        return (x, x);
    }
    let mut a = x;
    while a > 0 && in_word(row[a - 1]) {
        a -= 1;
    }
    let mut b = x;
    while b + 1 < row.len() && in_word(row[b + 1]) {
        b += 1;
    }
    (a, b)
}
