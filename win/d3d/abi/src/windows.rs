//! Windows's own types in Direct3D's structures and methods.

use crate::Stub;

/// TRUE or FALSE; not an i32, which means an HRESULT in the tables.
#[repr(transparent)]
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct BOOL(pub i32);

impl BOOL {
    pub const TRUE: BOOL = BOOL(1);
    pub const FALSE: BOOL = BOOL(0);

    /// Any number but 0 is true.
    pub const fn is(self) -> bool {
        self.0 != 0
    }
}

impl From<bool> for BOOL {
    fn from(b: bool) -> BOOL {
        BOOL(b as i32)
    }
}

impl Stub for BOOL {
    const VALUE: BOOL = BOOL::FALSE;
}

structures! {
    struct RECT {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }
    struct RGNDATA {
        rdh: RGNDATAHEADER,
        Buffer: [u8; 1],
    }
    struct POINT {
        x: i32,
        y: i32,
    }
    struct PALETTEENTRY {
        peRed: u8,
        peGreen: u8,
        peBlue: u8,
        peFlags: u8,
    }
    struct LUID {
        LowPart: u32,
        HighPart: i32,
    }
    struct RGNDATAHEADER {
        dwSize: u32,
        iType: u32,
        nCount: u32,
        nRgnSize: u32,
        rcBound: RECT,
    }
}
