//! C++ names as they were written, without what the decoration says of
//! their types: `?get@C@N@@QEAAHXZ` is `N::C::get`.
//!
//! Understood are plain names, constructors, destructors and the common
//! operators in classes, namespaces and unnamed namespaces. Templates and
//! names that refer back to a part before them stay as they are.

use alloc::vec::Vec;
use opos_shelltext::{Unit, fill};

/// Operators by their letter behind `??`.
const OPERATORS: &[(u8, &str)] = &[
    (b'2', "operator new"),
    (b'3', "operator delete"),
    (b'4', "operator="),
    (b'5', "operator>>"),
    (b'6', "operator<<"),
    (b'7', "operator!"),
    (b'8', "operator=="),
    (b'9', "operator!="),
    (b'A', "operator[]"),
    (b'C', "operator->"),
    (b'D', "operator*"),
    (b'E', "operator++"),
    (b'F', "operator--"),
    (b'G', "operator-"),
    (b'H', "operator+"),
    (b'I', "operator&"),
    (b'K', "operator/"),
    (b'L', "operator%"),
    (b'M', "operator<"),
    (b'N', "operator<="),
    (b'O', "operator>"),
    (b'P', "operator>="),
    (b'R', "operator()"),
    (b'S', "operator~"),
    (b'T', "operator^"),
    (b'U', "operator|"),
    (b'V', "operator&&"),
    (b'W', "operator||"),
];

/// A part of a name up to its `@`, and what follows.
fn part(s: &[u8]) -> Option<(&[u8], &[u8])> {
    let end = s.iter().position(|&c| c == b'@')?;
    let (part, rest) = (&s[..end], &s[end + 1..]);
    if part.starts_with(b"?A") {
        return Some((b"`anonymous namespace'", rest));
    }
    let plain = |(i, &c): (usize, &u8)| c.is_ascii_alphabetic() || matches!(c, b'_' | b'$') || c >= 0x80 || (i > 0 && c.is_ascii_digit());
    (end > 0 && part.iter().enumerate().all(plain)).then_some((part, rest))
}

/// The name with its scopes, if it is decorated in a way known here.
pub fn name(decorated: &[u8]) -> Option<Vec<u8>> {
    let s = decorated.strip_prefix(b"?")?;
    let (mut own, mut rest) = match s.strip_prefix(b"?") {
        // Constructors and destructors are named after their class.
        Some([b'0', rest @ ..]) => (part(rest)?.0.to_vec(), rest),
        Some([b'1', rest @ ..]) => ([b"~".as_slice(), part(rest)?.0].concat(), rest),
        Some([letter, rest @ ..]) => (OPERATORS.iter().find(|o| o.0 == *letter)?.1.as_bytes().to_vec(), rest),
        Some([]) => return None,
        None => part(s).map(|(own, rest)| (own.to_vec(), rest))?,
    };
    // The scopes, from the innermost to an empty one.
    while !rest.starts_with(b"@") {
        let (scope, more) = part(rest)?;
        own = [scope, b"::".as_slice(), own.as_slice()].concat();
        rest = more;
    }
    Some(own)
}

/// # Safety
/// `decorated` is null or NUL-terminated; `to` has `size` units.
unsafe fn undecorate<T: Unit>(decorated: *const T, to: *mut T, size: u32) -> u32 {
    if to.is_null() || size == 0 {
        return 0;
    }
    // SAFETY: the caller's word.
    let (decorated, to) = unsafe { (T::read(decorated), core::slice::from_raw_parts_mut(to, size as usize)) };
    match name(&opos_shelltext::to_ansi(&decorated)) {
        Some(name) => fill(&opos_shelltext::from_ansi(&name), to) as u32,
        None => fill(&decorated, to) as u32,
    }
}

/// The name as it was written, whatever the flags: OpOS leaves the types out
/// even when they are asked for. A name it cannot read comes back as it is.
///
/// # Safety
/// `decorated` is null or NUL-terminated; `to` has `size` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn UnDecorateSymbolName(decorated: *const u8, to: *mut u8, size: u32, _flags: u32) -> u32 {
    // SAFETY: the caller's word.
    unsafe { undecorate(decorated, to, size) }
}

/// # Safety
/// `decorated` is null or NUL-terminated; `to` has `size` units.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn UnDecorateSymbolNameW(decorated: *const u16, to: *mut u16, size: u32, _flags: u32) -> u32 {
    // SAFETY: the caller's word.
    unsafe { undecorate(decorated, to, size) }
}
