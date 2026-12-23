//! MulDiv, measured on Windows by `win/tests/c/muldiv.c`.

/// `a * b / c` to the nearest whole number, halves away from zero. -1 if it
/// does not fit (-2^31 counts as not fitting, and as an `a` or `b` too,
/// unless the other is 0) or if `c` is 0.
#[unsafe(no_mangle)]
pub extern "system" fn MulDiv(a: i32, b: i32, c: i32) -> i32 {
    if c == 0 || (a == i32::MIN && b != 0) || (b == i32::MIN && a != 0) {
        return -1;
    }
    let product = u64::from(a.unsigned_abs()) * u64::from(b.unsigned_abs());
    let by = u64::from(c.unsigned_abs());
    match i32::try_from((product + by / 2) / by) {
        Ok(n) if (a < 0) ^ (b < 0) ^ (c < 0) => -n,
        Ok(n) => n,
        Err(_) => -1,
    }
}
