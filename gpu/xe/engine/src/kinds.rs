//! Memory kinds: the 64 a command or a view names (MOCS), what the page
//! tables' bits mean, and the L3 cache's split.

use crate::Mmio;
use crate::regs::{KINDS_GLOBAL, KINDS_L3, L3_SPLIT, L3_TILES, PAGE_KINDS};
use opos_gputypes::mocs;

/// Kinds of the last-level cache and of the L3 (vol 6 p.15, p.17).
const UNCACHED: u32 = 1;
const WRITE_BACK: u32 = 3;

#[derive(Clone, Copy)]
struct Kind {
    l3: u32,
    last: u32,
    /// How long lines stay in the last-level cache: 3 the longest.
    age: u32,
    /// Further bits of its global half.
    more: u32,
}

const fn kind(l3: u32, last: u32, age: u32, more: u32) -> Kind {
    Kind { l3, last, age, more }
}

/// Both caches, as numbers the manual keeps free are filled too.
const BOTH: Kind = kind(WRITE_BACK, WRITE_BACK, 3, 0);
/// Neither.
const NONE: Kind = kind(UNCACHED, UNCACHED, 0, 0);
const NO_AGE_CHANGE: u32 = 1 << 6;
const SNOOPED: u32 = 3 << 17;
/// Only a part of the addresses is cached: which bits must be 0, and that it
/// is so for the opposite.
const fn part(bits: u32, opposite: u32) -> Kind {
    kind(WRITE_BACK, WRITE_BACK, 3, bits << 8 | opposite << 7)
}

/// The table the manual asks for (vol 6 p.21, 22); the numbers of `mocs` are
/// among it.
const KINDS: [Kind; 64] = {
    const L3: Kind = kind(WRITE_BACK, UNCACHED, 0, 0);
    /// The last-level cache alone.
    const LAST: Kind = kind(UNCACHED, WRITE_BACK, 3, 0);
    let mut k = [BOTH; 64];
    k[mocs::UNCACHED as usize] = NONE;
    k[4] = L3;
    k[5] = LAST;
    k[6] = kind(UNCACHED, WRITE_BACK, 1, 0);
    k[7] = kind(WRITE_BACK, WRITE_BACK, 1, 0);
    k[8] = kind(UNCACHED, WRITE_BACK, 2, 0);
    k[9] = kind(WRITE_BACK, WRITE_BACK, 2, 0);
    k[10] = kind(UNCACHED, WRITE_BACK, 3, NO_AGE_CHANGE);
    k[11] = kind(WRITE_BACK, WRITE_BACK, 3, NO_AGE_CHANGE);
    k[12] = kind(UNCACHED, WRITE_BACK, 1, NO_AGE_CHANGE);
    k[13] = kind(WRITE_BACK, WRITE_BACK, 1, NO_AGE_CHANGE);
    k[14] = kind(UNCACHED, WRITE_BACK, 2, NO_AGE_CHANGE);
    k[15] = kind(WRITE_BACK, WRITE_BACK, 2, NO_AGE_CHANGE);
    k[18] = kind(WRITE_BACK, WRITE_BACK, 3, SNOOPED);
    k[19] = part(7, 0);
    k[20] = part(3, 0);
    k[21] = part(1, 0);
    k[22] = part(3, 1);
    k[23] = part(7, 1);
    k[49] = L3;
    k[50] = LAST;
    k[51] = NONE;
    k[60] = LAST;
    k[mocs::SCREEN as usize] = L3;
    // The hardware's own: what leaves the L3 goes to the last-level cache.
    k[62] = LAST;
    k[63] = LAST;
    k
};

/// The global half of kind `i` (vol 6 p.16-18); target: the last-level cache.
fn global(i: usize) -> u32 {
    let k = KINDS[i];
    k.more | k.age << 4 | 1 << 2 | k.last
}

/// The L3 half (vol 6 p.15).
fn l3(i: usize) -> u32 {
    KINDS[i].l3 << 4
}

/// The bits that let a write change each of a register's two kinds.
const CHANGE: u32 = 1 << 31 | 1 << 15;

/// Ways of the L3 by use, of 120 (vol 7 p.4, number 6: 64 KB of each bank for
/// the URB, 16 for commands, the rest for all).
pub const SPLIT: u32 = 0x64 << 25 | 0x10 << 1;
/// Ways of tiles, depth and colour: none; the streamer's; and writes of parts
/// of a line are put together, as at reset.
pub const TILES: u32 = 4 << 4 | 1 << 2;

/// Fills all of it. Lost with a reset of the render engine (vol 14 H p.9).
pub fn fill(mmio: &dyn Mmio) {
    // Write back, combined, through, not at all: by the three bits of a page
    // table's entry, the others like the first (vol 2c-2 p.645).
    for (i, kind) in [3, 1, 2, 0, 3, 3, 3, 3].into_iter().enumerate() {
        mmio.write(PAGE_KINDS + 4 * i as u32, kind);
    }
    for i in 0..64 {
        mmio.write(KINDS_GLOBAL + 4 * i as u32, global(i));
    }
    for i in 0..32 {
        mmio.write(KINDS_L3 + 4 * i as u32, CHANGE | l3(2 * i + 1) << 16 | l3(2 * i));
    }
    mmio.write(L3_SPLIT, SPLIT);
    mmio.write(L3_TILES, TILES);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Rows of the manual's table: number, L3, last-level cache, age, more.
    #[test]
    fn the_manuals_table() {
        let row = |i: usize| (KINDS[i].l3, KINDS[i].last, KINDS[i].age, KINDS[i].more);
        assert_eq!([row(0), row(5), row(6), row(7)], [(3, 3, 3, 0), (1, 3, 3, 0), (1, 3, 1, 0), (3, 3, 1, 0)]);
        assert_eq!([row(8), row(9)], [(1, 3, 2, 0), (3, 3, 2, 0)]);
        assert_eq!([row(10), row(11), row(14), row(15)], [(1, 3, 3, 64), (3, 3, 3, 64), (1, 3, 2, 64), (3, 3, 2, 64)]);
        assert_eq!([row(2), row(3), row(4), row(48), row(49)], [(3, 3, 3, 0), (1, 1, 0, 0), (3, 1, 0, 0), (3, 3, 3, 0), (3, 1, 0, 0)]);
        assert_eq!([row(61), row(62), row(63)], [(3, 1, 0, 0), (1, 3, 3, 0), (1, 3, 3, 0)]);
    }

    /// What `mocs` promises the back end.
    #[test]
    fn the_contract() {
        assert_eq!((global(mocs::CACHED as usize) & 3, l3(mocs::CACHED as usize)), (WRITE_BACK, WRITE_BACK << 4));
        assert_eq!((global(mocs::UNCACHED as usize) & 3, l3(mocs::UNCACHED as usize)), (UNCACHED, UNCACHED << 4));
        // A picture on the screen is not in the last-level cache.
        assert_eq!(global(mocs::SCREEN as usize) & 3, UNCACHED);
    }
}
