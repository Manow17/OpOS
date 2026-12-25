//! The types of a VARIANT's value (VARTYPE), and Automation's errors.

pub const EMPTY: u16 = 0;
pub const NULL: u16 = 1;
pub const I2: u16 = 2;
pub const I4: u16 = 3;
pub const R4: u16 = 4;
pub const R8: u16 = 5;
pub const CY: u16 = 6;
pub const DATE: u16 = 7;
pub const BSTR: u16 = 8;
pub const DISPATCH: u16 = 9;
pub const ERROR: u16 = 10;
pub const BOOL: u16 = 11;
pub const VARIANT: u16 = 12;
pub const UNKNOWN: u16 = 13;
pub const DECIMAL: u16 = 14;
pub const I1: u16 = 16;
pub const UI1: u16 = 17;
pub const UI2: u16 = 18;
pub const UI4: u16 = 19;
pub const I8: u16 = 20;
pub const UI8: u16 = 21;
pub const INT: u16 = 22;
pub const UINT: u16 = 23;
const INT_PTR: u16 = 37;
const UINT_PTR: u16 = 38;

/// The value is a SAFEARRAY of the type.
pub const ARRAY: u16 = 0x2000;
/// The value is a pointer to one of the type.
pub const BYREF: u16 = 0x4000;
const TYPE_MASK: u16 = 0xFFF;

pub const DISP_E_PARAMNOTFOUND: i32 = 0x8002_0004_u32 as i32;
pub const DISP_E_TYPEMISMATCH: i32 = 0x8002_0005_u32 as i32;
pub const DISP_E_BADVARTYPE: i32 = 0x8002_0008_u32 as i32;
pub const DISP_E_OVERFLOW: i32 = 0x8002_000A_u32 as i32;
pub const DISP_E_BADINDEX: i32 = 0x8002_000B_u32 as i32;
pub const DISP_E_ARRAYISLOCKED: i32 = 0x8002_000D_u32 as i32;

/// The bytes one value of the type takes in an array, if arrays can hold it.
/// Records cannot be: OpOS has no type descriptions.
pub fn size(vt: u16) -> Option<usize> {
    Some(match vt {
        I1 | UI1 => 1,
        I2 | UI2 | BOOL => 2,
        I4 | UI4 | INT | UINT | R4 | ERROR => 4,
        R8 | CY | DATE | BSTR | DISPATCH | UNKNOWN | I8 | UI8 | INT_PTR | UINT_PTR => 8,
        DECIMAL => 16,
        VARIANT => 24,
        _ => return None,
    })
}

/// Whether a VARIANT may have the type.
pub fn is_variant(vt: u16) -> bool {
    let (base, flags) = (vt & TYPE_MASK, vt & !TYPE_MASK);
    match base {
        EMPTY | NULL => flags == 0,
        I2..=DECIMAL | I1..=UINT => flags & !(ARRAY | BYREF) == 0,
        _ => false,
    }
}

/// How many bits the integer type has, and whether it has a sign.
pub fn integer(vt: u16) -> Option<(u32, bool)> {
    Some(match vt {
        I1 => (8, true),
        UI1 => (8, false),
        I2 => (16, true),
        UI2 => (16, false),
        I4 | INT => (32, true),
        UI4 | UINT => (32, false),
        I8 => (64, true),
        UI8 => (64, false),
        _ => return None,
    })
}
