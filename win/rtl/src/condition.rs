//! The condition masks of VerifyVersionInfo: three bits for each part of a
//! version, a part being a VER_ bit.

/// The bits of a condition in a mask.
const BITS: u32 = 3;
/// Set in every mask.
const VALID: u64 = 1 << 63;

/// `mask` with `condition` added for `part` (the highest VER_ bit counts);
/// for no part it is 0, as on Windows.
pub fn add(mask: u64, part: u32, condition: u8) -> u64 {
    if part == 0 {
        return 0;
    }
    mask | VALID | u64::from(condition & 7).checked_shl(part.ilog2() * BITS).unwrap_or(0)
}

/// The condition `mask` has for `part`, a VER_ bit.
pub fn of(mask: u64, part: u32) -> u64 {
    mask >> (part.ilog2() * BITS) & 7
}
