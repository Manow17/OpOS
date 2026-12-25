//! Going through a heap piece by piece, as HeapWalk does: each segment, its
//! blocks and what is not committed of it, then the large blocks. An address
//! is all that is needed to go on from a piece, so nothing is kept between
//! two steps.

use super::{FENCE, HEADER, Heap, INUSE, LARGE_HEADER, LargeHeader, Pages, SEGMENT_HEADER, SIZE_MASK, Segment};

/// The index of the large blocks, which are in no segment.
const NO_SEGMENT: u8 = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PieceKind {
    /// A segment: `size` is that of its own header.
    Segment { committed: usize, uncommitted: usize, first: *mut u8, last: *mut u8 },
    Uncommitted,
    Free,
    Busy,
}

/// A piece of a heap.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Piece {
    pub data: *mut u8,
    pub size: usize,
    /// Bytes the heap needs for it besides.
    pub overhead: usize,
    pub segment: u8,
    pub kind: PieceKind,
}

impl<P: Pages> Heap<P> {
    /// The piece after the one at `after` (its `data`), or the first if that
    /// is null. None at the end, or if `after` is no piece of this heap.
    ///
    /// # Safety
    /// Callers serialise all access to the heap; `after` is null or the data
    /// of a piece got since the heap was last changed.
    pub unsafe fn piece_after(&self, after: *mut u8) -> Option<Piece> {
        let (mut segment, mut index) = (self.segments, 0u8);
        if after.is_null() {
            // SAFETY: as documented.
            return unsafe { self.segment_piece(segment, index) }.or_else(|| self.large_piece(self.large_list));
        }
        while !segment.is_null() {
            let base = segment as *mut u8;
            // SAFETY: our own segment.
            let (size, committed, next) = unsafe { ((*segment).size, (*segment).committed, (*segment).next) };
            let offset = (after as usize).wrapping_sub(base as usize);
            if offset == 0 {
                // SAFETY: the first block follows the segment's header.
                return unsafe { self.block_piece(segment, index, base.wrapping_add(SEGMENT_HEADER)) };
            }
            if offset < committed {
                let block = after.wrapping_sub(HEADER);
                if block == self.top {
                    // SAFETY: as documented.
                    return unsafe { self.uncommitted_piece(segment, index) };
                }
                // SAFETY: `after` is a block's data, so its header is there.
                let length = (unsafe { Self::size_flags(block) } & SIZE_MASK) as usize;
                // SAFETY: the next block, or the segment's fence, follows.
                return unsafe { self.block_piece(segment, index, block.wrapping_add(length)) };
            }
            // (Another segment may start right where a whole one ends.)
            if offset == committed && committed < size {
                // SAFETY: as documented.
                return unsafe { self.segment_piece(next, index.saturating_add(1)) }.or_else(|| self.large_piece(self.large_list));
            }
            (segment, index) = (next, index.saturating_add(1));
        }
        let large = after.wrapping_sub(LARGE_HEADER + HEADER) as *mut LargeHeader;
        let mut l = self.large_list;
        while !l.is_null() {
            // SAFETY: our own large headers.
            let next = unsafe { (*l).next };
            if l == large {
                return self.large_piece(next);
            }
            l = next;
        }
        None
    }

    unsafe fn segment_piece(&self, segment: *mut Segment, index: u8) -> Option<Piece> {
        if segment.is_null() {
            return None;
        }
        let base = segment as *mut u8;
        // SAFETY: our own segment.
        let (size, committed) = unsafe { ((*segment).size, (*segment).committed) };
        let kind = PieceKind::Segment { committed, uncommitted: size - committed, first: base.wrapping_add(SEGMENT_HEADER), last: base.wrapping_add(size) };
        Some(Piece { data: base, size: SEGMENT_HEADER, overhead: 0, segment: index, kind })
    }

    /// The block at `b`, or what comes after the segment's last one.
    unsafe fn block_piece(&self, segment: *mut Segment, index: u8, b: *mut u8) -> Option<Piece> {
        // SAFETY: our own segment.
        let committed_end = segment as usize + unsafe { (*segment).committed };
        let data = b.wrapping_add(HEADER);
        if data as usize >= committed_end {
            // SAFETY: as documented.
            return unsafe { self.uncommitted_piece(segment, index) };
        }
        if b == self.top {
            return Some(Piece { data, size: committed_end - data as usize, overhead: HEADER, segment: index, kind: PieceKind::Free });
        }
        // SAFETY: a header in committed memory.
        let v = unsafe { Self::size_flags(b) };
        let length = (v & SIZE_MASK) as usize;
        if v & FENCE != 0 || length == 0 {
            // SAFETY: as documented.
            return unsafe { self.uncommitted_piece(segment, index) };
        }
        let busy = v & INUSE != 0;
        let overhead = HEADER + if busy { ((v >> 48) & 0xFF) as usize } else { 0 };
        Some(Piece { data, size: length - overhead, overhead, segment: index, kind: if busy { PieceKind::Busy } else { PieceKind::Free } })
    }

    /// The part of the segment that is only reserved, or else what follows
    /// the segment.
    unsafe fn uncommitted_piece(&self, segment: *mut Segment, index: u8) -> Option<Piece> {
        // SAFETY: our own segment.
        let (size, committed, next) = unsafe { ((*segment).size, (*segment).committed, (*segment).next) };
        if committed < size {
            let data = (segment as *mut u8).wrapping_add(committed);
            return Some(Piece { data, size: size - committed, overhead: 0, segment: index, kind: PieceKind::Uncommitted });
        }
        // SAFETY: as documented.
        unsafe { self.segment_piece(next, index.saturating_add(1)) }.or_else(|| self.large_piece(self.large_list))
    }

    fn large_piece(&self, large: *mut LargeHeader) -> Option<Piece> {
        if large.is_null() {
            return None;
        }
        // SAFETY: our own large header.
        let size = unsafe { (*large).requested };
        Some(Piece { data: (large as *mut u8).wrapping_add(LARGE_HEADER + HEADER), size, overhead: LARGE_HEADER + HEADER, segment: NO_SEGMENT, kind: PieceKind::Busy })
    }

    /// The size of the largest free block (HeapCompact; free blocks are
    /// joined when they are freed).
    ///
    /// # Safety
    /// Callers serialise all access to the heap.
    pub unsafe fn largest_free(&self) -> usize {
        let (mut largest, mut at) = (0, core::ptr::null_mut());
        // SAFETY: as documented; nothing changes the heap meanwhile.
        while let Some(piece) = unsafe { self.piece_after(at) } {
            if piece.kind == PieceKind::Free {
                largest = largest.max(piece.size);
            }
            at = piece.data;
        }
        largest
    }
}
