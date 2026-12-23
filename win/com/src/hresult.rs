//! The HRESULTs that COM itself and most interfaces use (winerror.h's
//! names and values).

pub const S_OK: i32 = 0;
pub const S_FALSE: i32 = 1;

pub const E_NOTIMPL: i32 = 0x8000_4001_u32 as i32;
pub const E_NOINTERFACE: i32 = 0x8000_4002_u32 as i32;
pub const E_POINTER: i32 = 0x8000_4003_u32 as i32;
pub const E_ABORT: i32 = 0x8000_4004_u32 as i32;
pub const E_FAIL: i32 = 0x8000_4005_u32 as i32;
pub const E_UNEXPECTED: i32 = 0x8000_FFFF_u32 as i32;
pub const E_ACCESSDENIED: i32 = 0x8007_0005_u32 as i32;
pub const E_HANDLE: i32 = 0x8007_0006_u32 as i32;
pub const E_OUTOFMEMORY: i32 = 0x8007_000E_u32 as i32;
pub const E_INVALIDARG: i32 = 0x8007_0057_u32 as i32;

pub const RPC_E_CHANGED_MODE: i32 = 0x8001_0106_u32 as i32;
pub const CLASS_E_NOAGGREGATION: i32 = 0x8004_0110_u32 as i32;
pub const CLASS_E_CLASSNOTAVAILABLE: i32 = 0x8004_0111_u32 as i32;
pub const REGDB_E_CLASSNOTREG: i32 = 0x8004_0154_u32 as i32;
pub const CO_E_NOTINITIALIZED: i32 = 0x8004_01F0_u32 as i32;
pub const CO_E_ERRORINDLL: i32 = 0x8004_01F9_u32 as i32;
