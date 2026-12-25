//! IP addresses and their text: `RtlIpv4StringToAddress`,
//! `RtlIpv6AddressToString` and the others. The rules are in `opos_rtl::ip`.
//!
//! Measured on Windows 11 (k32ip.c): the plain functions stop where the
//! address ends and say where, or where it is wrong; the `Ex` functions want
//! the whole text. A text that does not fit is an invalid parameter and
//! leaves the length needed, with the NUL. Ports are in network order.

use crate::strings::count;
use alloc::vec::Vec;
use opos_rtl::ip;

const STATUS_SUCCESS: i32 = 0;
const STATUS_INVALID_PARAMETER: i32 = 0xC000_000Du32 as i32;

/// A character of a text: narrow or wide.
trait Unit: Copy + Default + PartialEq + Into<u32> + From<u8> {}

impl Unit for u8 {}
impl Unit for u16 {}

/// The characters at `p`.
///
/// # Safety
/// `p` ends with a NUL, and is not freed while they are used.
unsafe fn text<'a, C: Unit>(p: *const C) -> &'a [C] {
    // SAFETY: the caller's contract.
    unsafe { core::slice::from_raw_parts(p, count(p)) }
}

/// Copies `text` and a NUL to `out`; returns where the NUL is.
///
/// # Safety
/// `out` has room for them.
unsafe fn put<C: Unit>(text: &[u8], out: *mut C) -> *mut C {
    // SAFETY: the caller's contract.
    unsafe {
        for (i, &c) in text.iter().enumerate() {
            out.add(i).write(c.into());
        }
        let end = out.add(text.len());
        end.write(C::default());
        end
    }
}

/// [`put`] for the `Ex` functions: `length` has the room, and gets what the
/// text takes with its NUL.
///
/// # Safety
/// The pointers are null, or writable and `out` for `length` characters.
unsafe fn put_sized<C: Unit>(text: Option<Vec<u8>>, out: *mut C, length: *mut u32) -> i32 {
    let Some(text) = text.filter(|_| !length.is_null()) else { return STATUS_INVALID_PARAMETER };
    // SAFETY: the caller's contract.
    unsafe {
        let room = length.read();
        if out.is_null() {
            return STATUS_INVALID_PARAMETER;
        }
        length.write(text.len() as u32 + 1);
        if (room as usize) <= text.len() {
            return STATUS_INVALID_PARAMETER;
        }
        put(&text, out);
    }
    STATUS_SUCCESS
}

/// The answer of a plain reading function: the address goes to `out`, where
/// it ends or is wrong to `end`.
///
/// # Safety
/// The pointers are writable.
unsafe fn read<C, A>(p: *const C, found: Result<(A, usize), usize>, end: *mut *const C, out: *mut A) -> i32 {
    // SAFETY: the caller's contract; the end is in the text or at its NUL.
    unsafe {
        match found {
            Ok((address, at)) => {
                out.write(address);
                end.write(p.add(at));
                STATUS_SUCCESS
            }
            Err(at) => {
                end.write(p.add(at));
                STATUS_INVALID_PARAMETER
            }
        }
    }
}

/// The two functions that write an IPv4 address, and the two that read one.
macro_rules! v4 {
    ($unit:ty, $to_text:ident, $to_text_ex:ident, $from_text:ident, $from_text_ex:ident) => {
        /// # Safety
        /// `out` has room for 16 characters.
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $to_text(address: *const [u8; 4], out: *mut $unit) -> *mut $unit {
            // SAFETY: the caller's contract.
            unsafe { put(&ip::format_v4(address.read(), 0), out) }
        }

        /// # Safety
        /// The pointers are null, or valid and `out` for `length` characters.
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $to_text_ex(address: *const [u8; 4], port: u16, out: *mut $unit, length: *mut u32) -> i32 {
            // SAFETY: the caller's contract.
            unsafe { put_sized(address.as_ref().map(|&a| ip::format_v4(a, u16::from_be(port))), out, length) }
        }

        /// # Safety
        /// `s` ends with a NUL; the others are writable.
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $from_text(s: *const $unit, strict: u8, end: *mut *const $unit, address: *mut [u8; 4]) -> i32 {
            // SAFETY: the caller's contract.
            unsafe { read(s, ip::parse_v4(text(s), strict != 0), end, address) }
        }

        /// # Safety
        /// `s` is null or ends with a NUL; the others are null or writable.
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $from_text_ex(s: *const $unit, strict: u8, address: *mut [u8; 4], port: *mut u16) -> i32 {
            if s.is_null() || address.is_null() || port.is_null() {
                return STATUS_INVALID_PARAMETER;
            }
            // SAFETY: the caller's contract.
            unsafe {
                let Some((a, p)) = ip::parse_v4_port(text(s), strict != 0) else { return STATUS_INVALID_PARAMETER };
                address.write(a);
                let Some(p) = p else { return STATUS_INVALID_PARAMETER };
                port.write_unaligned(p.to_be());
            }
            STATUS_SUCCESS
        }
    };
}

/// As [`v4`], for IPv6 addresses.
macro_rules! v6 {
    ($unit:ty, $to_text:ident, $to_text_ex:ident, $from_text:ident, $from_text_ex:ident) => {
        /// # Safety
        /// `out` has room for 46 characters.
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $to_text(address: *const [u8; 16], out: *mut $unit) -> *mut $unit {
            // SAFETY: the caller's contract.
            unsafe { put(&ip::format_v6(&*address, 0, 0), out) }
        }

        /// # Safety
        /// The pointers are null, or valid and `out` for `length` characters.
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $to_text_ex(address: *const [u8; 16], scope: u32, port: u16, out: *mut $unit, length: *mut u32) -> i32 {
            // SAFETY: the caller's contract.
            unsafe { put_sized(address.as_ref().map(|a| ip::format_v6(a, scope, u16::from_be(port))), out, length) }
        }

        /// # Safety
        /// `s` ends with a NUL; the others are writable.
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $from_text(s: *const $unit, end: *mut *const $unit, address: *mut [u8; 16]) -> i32 {
            // SAFETY: the caller's contract.
            unsafe { read(s, ip::parse_v6(text(s)), end, address) }
        }

        /// # Safety
        /// `s` is null or ends with a NUL; the others are null or writable.
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $from_text_ex(s: *const $unit, address: *mut [u8; 16], scope: *mut u32, port: *mut u16) -> i32 {
            if s.is_null() || address.is_null() || scope.is_null() || port.is_null() {
                return STATUS_INVALID_PARAMETER;
            }
            // SAFETY: the caller's contract.
            unsafe {
                let Some((a, id, p)) = ip::parse_v6_port(text(s)) else { return STATUS_INVALID_PARAMETER };
                address.write(a);
                scope.write_unaligned(id);
                port.write_unaligned(p.to_be());
            }
            STATUS_SUCCESS
        }
    };
}

v4!(u8, RtlIpv4AddressToStringA, RtlIpv4AddressToStringExA, RtlIpv4StringToAddressA, RtlIpv4StringToAddressExA);
v4!(u16, RtlIpv4AddressToStringW, RtlIpv4AddressToStringExW, RtlIpv4StringToAddressW, RtlIpv4StringToAddressExW);
v6!(u8, RtlIpv6AddressToStringA, RtlIpv6AddressToStringExA, RtlIpv6StringToAddressA, RtlIpv6StringToAddressExA);
v6!(u16, RtlIpv6AddressToStringW, RtlIpv6AddressToStringExW, RtlIpv6StringToAddressW, RtlIpv6StringToAddressExW);
