//! The VarXFromY functions: one simple type from another, by the rules of
//! `value.rs`. VarDateFromStr is there and always a mismatch: OpOS reads no
//! dates from texts.

use crate::bstr;
use crate::kind::*;
use crate::value::{self, Place};

/// An argument's bits. Integers, BOOL and CURRENCY come in the low bits of a
/// register whose other bits are anything.
trait Bits {
    fn bits(self) -> u64;
}

impl Bits for u64 {
    fn bits(self) -> u64 {
        self
    }
}

impl Bits for f32 {
    fn bits(self) -> u64 {
        u64::from(self.to_bits())
    }
}

impl Bits for f64 {
    fn bits(self) -> u64 {
        self.to_bits()
    }
}

/// Functions from one type to others.
macro_rules! numbers {
    ($($from:ident: $argument:ty => $($name:ident $to:ident),*;)*) => {
        $($(
            /// # Safety
            /// `out` has room for a value of the type.
            #[unsafe(no_mangle)]
            pub unsafe extern "system" fn $name(v: $argument, out: *mut u8) -> i32 {
                let place = Place { lcid: 0, words: false, flags: 0 };
                // SAFETY: the caller's word; no strings.
                unsafe { value::give(v.bits(), $from, $to, &place, out) }
            }
        )*)*
    };
}

/// Functions to a new BSTR.
macro_rules! to_text {
    ($($name:ident($from:ident: $argument:ty);)*) => {
        $(
            /// # Safety
            /// `out` is writable.
            #[unsafe(no_mangle)]
            pub unsafe extern "system" fn $name(v: $argument, lcid: u32, flags: u32, out: *mut *mut u16) -> i32 {
                // VarBstrFromBool always writes words.
                let place = Place { lcid, words: true, flags };
                // SAFETY: the caller's word; no strings go in.
                unsafe { value::give(v.bits(), $from, BSTR, &place, out.cast()) }
            }
        )*
    };
}

/// Functions from a string.
macro_rules! from_text {
    ($($name:ident -> $to:ident;)*) => {
        $(
            /// # Safety
            /// `s` is null or NUL-terminated; `out` has room for a value of
            /// the type.
            #[unsafe(no_mangle)]
            pub unsafe extern "system" fn $name(s: *const u16, lcid: u32, _flags: u32, out: *mut u8) -> i32 {
                // SAFETY: the caller's word.
                unsafe { read(s, lcid, $to, out) }
            }
        )*
    };
}

/// # Safety
/// `s` is null or NUL-terminated; `out` has room for a value of type `to`.
unsafe fn read(s: *const u16, lcid: u32, to: u16, out: *mut u8) -> i32 {
    let place = Place { lcid, words: false, flags: 0 };
    // SAFETY: the caller's word; the BSTR lives until it is freed here.
    unsafe {
        let text = bstr::SysAllocString(s);
        let status = value::give(text as usize as u64, BSTR, to, &place, out);
        bstr::SysFreeString(text);
        status
    }
}

numbers! {
    I1: u64 =>
        VarUI1FromI1 UI1, VarI2FromI1 I2, VarUI2FromI1 UI2, VarI4FromI1 I4, VarUI4FromI1 UI4, VarI8FromI1 I8, VarUI8FromI1 UI8,
        VarR4FromI1 R4, VarR8FromI1 R8, VarCyFromI1 CY, VarDateFromI1 DATE, VarBoolFromI1 BOOL;
    UI1: u64 =>
        VarI1FromUI1 I1, VarI2FromUI1 I2, VarUI2FromUI1 UI2, VarI4FromUI1 I4, VarUI4FromUI1 UI4, VarI8FromUI1 I8,
        VarUI8FromUI1 UI8, VarR4FromUI1 R4, VarR8FromUI1 R8, VarCyFromUI1 CY, VarDateFromUI1 DATE, VarBoolFromUI1 BOOL;
    I2: u64 =>
        VarI1FromI2 I1, VarUI1FromI2 UI1, VarUI2FromI2 UI2, VarI4FromI2 I4, VarUI4FromI2 UI4, VarI8FromI2 I8, VarUI8FromI2 UI8,
        VarR4FromI2 R4, VarR8FromI2 R8, VarCyFromI2 CY, VarDateFromI2 DATE, VarBoolFromI2 BOOL;
    UI2: u64 =>
        VarI1FromUI2 I1, VarUI1FromUI2 UI1, VarI2FromUI2 I2, VarI4FromUI2 I4, VarUI4FromUI2 UI4, VarI8FromUI2 I8,
        VarUI8FromUI2 UI8, VarR4FromUI2 R4, VarR8FromUI2 R8, VarCyFromUI2 CY, VarDateFromUI2 DATE, VarBoolFromUI2 BOOL;
    I4: u64 =>
        VarI1FromI4 I1, VarUI1FromI4 UI1, VarI2FromI4 I2, VarUI2FromI4 UI2, VarUI4FromI4 UI4, VarR4FromI4 R4, VarR8FromI4 R8,
        VarCyFromI4 CY, VarDateFromI4 DATE, VarBoolFromI4 BOOL;
    UI4: u64 =>
        VarI1FromUI4 I1, VarUI1FromUI4 UI1, VarI2FromUI4 I2, VarUI2FromUI4 UI2, VarI4FromUI4 I4, VarI8FromUI4 I8,
        VarUI8FromUI4 UI8, VarR4FromUI4 R4, VarR8FromUI4 R8, VarCyFromUI4 CY, VarDateFromUI4 DATE, VarBoolFromUI4 BOOL;
    I8: u64 =>
        VarI1FromI8 I1, VarUI1FromI8 UI1, VarI2FromI8 I2, VarUI2FromI8 UI2, VarI4FromI8 I4, VarUI4FromI8 UI4, VarUI8FromI8 UI8,
        VarR4FromI8 R4, VarR8FromI8 R8, VarCyFromI8 CY, VarDateFromI8 DATE, VarBoolFromI8 BOOL;
    UI8: u64 =>
        VarI1FromUI8 I1, VarUI1FromUI8 UI1, VarI2FromUI8 I2, VarUI2FromUI8 UI2, VarI4FromUI8 I4, VarUI4FromUI8 UI4,
        VarI8FromUI8 I8, VarR4FromUI8 R4, VarR8FromUI8 R8, VarCyFromUI8 CY, VarDateFromUI8 DATE, VarBoolFromUI8 BOOL;
    R4: f32 =>
        VarI1FromR4 I1, VarUI1FromR4 UI1, VarI2FromR4 I2, VarUI2FromR4 UI2, VarI4FromR4 I4, VarUI4FromR4 UI4, VarI8FromR4 I8,
        VarUI8FromR4 UI8, VarR8FromR4 R8, VarCyFromR4 CY, VarDateFromR4 DATE, VarBoolFromR4 BOOL;
    R8: f64 =>
        VarI1FromR8 I1, VarUI1FromR8 UI1, VarI2FromR8 I2, VarUI2FromR8 UI2, VarI4FromR8 I4, VarUI4FromR8 UI4, VarI8FromR8 I8,
        VarUI8FromR8 UI8, VarR4FromR8 R4, VarCyFromR8 CY, VarDateFromR8 DATE, VarBoolFromR8 BOOL;
    CY: u64 =>
        VarI1FromCy I1, VarUI1FromCy UI1, VarI2FromCy I2, VarUI2FromCy UI2, VarI4FromCy I4, VarUI4FromCy UI4, VarI8FromCy I8,
        VarUI8FromCy UI8, VarR4FromCy R4, VarR8FromCy R8, VarDateFromCy DATE, VarBoolFromCy BOOL;
    DATE: f64 =>
        VarI1FromDate I1, VarUI1FromDate UI1, VarI2FromDate I2, VarUI2FromDate UI2, VarI4FromDate I4, VarUI4FromDate UI4,
        VarI8FromDate I8, VarUI8FromDate UI8, VarR4FromDate R4, VarR8FromDate R8, VarCyFromDate CY, VarBoolFromDate BOOL;
    BOOL: u64 =>
        VarI1FromBool I1, VarUI1FromBool UI1, VarI2FromBool I2, VarUI2FromBool UI2, VarI4FromBool I4, VarUI4FromBool UI4,
        VarI8FromBool I8, VarUI8FromBool UI8, VarR4FromBool R4, VarR8FromBool R8, VarCyFromBool CY, VarDateFromBool DATE;
}

to_text! {
    VarBstrFromI1(I1: u64);
    VarBstrFromUI1(UI1: u64);
    VarBstrFromI2(I2: u64);
    VarBstrFromUI2(UI2: u64);
    VarBstrFromI4(I4: u64);
    VarBstrFromUI4(UI4: u64);
    VarBstrFromI8(I8: u64);
    VarBstrFromUI8(UI8: u64);
    VarBstrFromR4(R4: f32);
    VarBstrFromR8(R8: f64);
    VarBstrFromCy(CY: u64);
    VarBstrFromDate(DATE: f64);
    VarBstrFromBool(BOOL: u64);
}

from_text! {
    VarI1FromStr -> I1;
    VarUI1FromStr -> UI1;
    VarI2FromStr -> I2;
    VarUI2FromStr -> UI2;
    VarI4FromStr -> I4;
    VarUI4FromStr -> UI4;
    VarI8FromStr -> I8;
    VarUI8FromStr -> UI8;
    VarR4FromStr -> R4;
    VarR8FromStr -> R8;
    VarCyFromStr -> CY;
    VarDateFromStr -> DATE;
    VarBoolFromStr -> BOOL;
}
