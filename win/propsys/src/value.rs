//! What a PROPVARIANT says. A VARIANT has the same first two fields and the
//! same size, and is read alike.
//!
//! Measured: a pointer that is null is an invalid argument, but for the two
//! strings of UTF-16, which are then empty (a null VT_LPWSTR crashes some of
//! Windows's functions); errors and currencies have no value for these
//! functions; a vector of one element is that element, one of none is empty.

use crate::sys::{FileTimeToSystemTime, SystemTime, TYPE_E_TYPEMISMATCH, VariantTimeToSystemTime};
use alloc::vec::Vec;
use opos_com::{E_INVALIDARG, Guid};
use opos_shelltext::Unit;

/// PROPVARIANT, and VARIANT: a type, and 16 bytes that the type explains.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct PropVariant {
    pub vt: u16,
    pub reserved: [u16; 3],
    pub data: [u64; 2],
}

impl PropVariant {
    pub const EMPTY: Self = Self { vt: EMPTY, reserved: [0; 3], data: [0; 2] };

    pub fn new(vt: u16, bits: u64) -> Self {
        Self { vt, reserved: [0; 3], data: [bits, 0] }
    }

    fn pointer<T>(&self, n: usize) -> *const T {
        self.data[n] as usize as *const T
    }
}

// VT_*, by their names there.
pub const EMPTY: u16 = 0;
pub const NULL: u16 = 1;
pub const I2: u16 = 2;
pub const I4: u16 = 3;
pub const R4: u16 = 4;
pub const R8: u16 = 5;
pub const DATE: u16 = 7;
pub const BSTR: u16 = 8;
const DISPATCH: u16 = 9;
pub const BOOL: u16 = 11;
const UNKNOWN: u16 = 13;
pub const I1: u16 = 16;
pub const UI1: u16 = 17;
pub const UI2: u16 = 18;
pub const UI4: u16 = 19;
pub const I8: u16 = 20;
pub const UI8: u16 = 21;
pub const INT: u16 = 22;
pub const UINT: u16 = 23;
pub const LPSTR: u16 = 30;
pub const LPWSTR: u16 = 31;
pub const FILETIME: u16 = 64;
const STREAM: u16 = 66;
const STORED_OBJECT: u16 = 69;
pub const CLSID: u16 = 72;
pub const VECTOR: u16 = 0x1000;
pub const ARRAY: u16 = 0x2000;

/// VARIANT_TRUE.
pub const TRUE: i16 = -1;

/// A value without its type's details.
pub enum Value {
    /// VT_EMPTY and VT_NULL.
    Nothing,
    Integer(i128),
    /// A VARIANT_BOOL as it stands there.
    Bool(i16),
    Real(f64),
    Text(Vec<u16>),
    Time(SystemTime),
    Id(Guid),
    /// The elements of a vector that has not exactly one.
    Many(Vec<Value>),
}

/// How many bytes an element of a vector of `vt` has.
fn element(vt: u16) -> Option<usize> {
    Some(match vt {
        I1 | UI1 => 1,
        I2 | UI2 | BOOL => 2,
        I4 | UI4 | R4 => 4,
        I8 | UI8 | R8 | DATE | FILETIME | BSTR | LPSTR | LPWSTR => 8,
        _ => return None,
    })
}

/// The elements of a vector.
///
/// # Safety
/// `v` is a valid VT_VECTOR of `vt`.
unsafe fn elements(v: &PropVariant, vt: u16) -> Result<Value, i32> {
    let size = element(vt).ok_or(TYPE_E_TYPEMISMATCH)?;
    let (count, first) = (v.data[0] as u32 as usize, v.pointer::<u8>(1));
    let mut all = Vec::new();
    for i in 0..count {
        let mut bits = [0; 8];
        // SAFETY: the caller's word: `count` elements of that size, which
        // are values themselves.
        unsafe {
            core::ptr::copy_nonoverlapping(first.add(i * size), bits.as_mut_ptr(), size);
            all.push(read(&PropVariant::new(vt, u64::from_le_bytes(bits)))?);
        }
    }
    Ok(match all.len() {
        0 => Value::Nothing,
        1 => all.remove(0),
        _ => Value::Many(all),
    })
}

/// What `v` says.
///
/// # Safety
/// `v` is valid: its pointers are good for what the type says.
pub unsafe fn read(v: &PropVariant) -> Result<Value, i32> {
    let bits = v.data[0];
    let mut time = SystemTime::default();
    // SAFETY: the caller's word; a place for the time.
    unsafe {
        Ok(match v.vt {
            EMPTY | NULL => Value::Nothing,
            I1 => Value::Integer((bits as i8).into()),
            UI1 => Value::Integer((bits as u8).into()),
            I2 => Value::Integer((bits as i16).into()),
            UI2 => Value::Integer((bits as u16).into()),
            I4 | INT => Value::Integer((bits as i32).into()),
            UI4 | UINT => Value::Integer((bits as u32).into()),
            I8 => Value::Integer((bits as i64).into()),
            UI8 => Value::Integer(bits.into()),
            BOOL => Value::Bool(bits as i16),
            R4 => Value::Real(f32::from_bits(bits as u32).into()),
            R8 => Value::Real(f64::from_bits(bits)),
            DATE if VariantTimeToSystemTime(f64::from_bits(bits), &mut time) != 0 => Value::Time(time),
            FILETIME if FileTimeToSystemTime(&bits, &mut time) != 0 => Value::Time(time),
            BSTR | LPWSTR => Value::Text(u16::read(v.pointer(0))),
            LPSTR | CLSID | DISPATCH | UNKNOWN | STREAM..=STORED_OBJECT if bits == 0 => return Err(E_INVALIDARG),
            LPSTR => Value::Text(u8::read(v.pointer(0))),
            CLSID => Value::Id(v.pointer::<Guid>(0).read_unaligned()),
            vt if vt & !0xFFF == VECTOR => return elements(v, vt & 0xFFF),
            _ => return Err(TYPE_E_TYPEMISMATCH),
        })
    }
}
