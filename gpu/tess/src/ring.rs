//! The numbers of the points along the sides of a frame.

/// The points of a side in order, from corner to corner. The last one is told by
/// itself, since the last side of a frame ends where the first began.
#[derive(Clone, Copy)]
pub struct Row {
    first: u32,
    last: u32,
    pieces: u32,
    back: bool,
}

impl Row {
    /// One point.
    pub fn dot(at: u32) -> Row {
        Row { first: at, last: at, pieces: 0, back: false }
    }

    /// `pieces` pieces from `first` up.
    pub fn up(first: u32, pieces: u32) -> Row {
        Row { first, last: first + pieces, pieces, back: false }
    }

    /// The same points from the other end.
    pub fn back(self) -> Row {
        Row { back: !self.back, ..self }
    }

    pub fn pieces(&self) -> u32 {
        self.pieces
    }

    #[inline]
    pub fn at(&self, number: u32) -> u32 {
        let number = if self.back { self.pieces - number } else { number };
        if number == self.pieces { self.last } else { self.first + number }
    }
}

/// The sides of a frame whose points are numbered round about from `first`.
pub fn around<const SIDES: usize>(first: u32, pieces: [u32; SIDES]) -> [Row; SIDES] {
    let mut next = first;
    let mut rows = pieces.map(|pieces| {
        let row = Row::up(next, pieces);
        next += pieces;
        row
    });
    rows[SIDES - 1].last = first;
    rows
}
