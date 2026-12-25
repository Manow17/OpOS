//! CONFIGRET codes, and the system errors they stand for.

pub const SUCCESS: u32 = 0;
pub const INVALID_POINTER: u32 = 3;
pub const INVALID_FLAG: u32 = 4;
pub const INVALID_NODE: u32 = 5;
pub const NO_SUCH_NODE: u32 = 0xD;
pub const FAILURE: u32 = 0x13;
pub const BUFFER_SMALL: u32 = 0x1A;
pub const INVALID_DEVICE_ID: u32 = 0x1E;
pub const INVALID_DATA: u32 = 0x1F;
pub const NO_SUCH_VALUE: u32 = 0x25;
pub const NO_SUCH_KEY: u32 = 0x2E;
pub const ACCESS_DENIED: u32 = 0x33;
pub const INVALID_PROPERTY: u32 = 0x35;
pub const NO_SUCH_INTERFACE: u32 = 0x37;

/// Code and system error, as measured; the others have none.
const ERRORS: [(u32, u32); 22] = [
    (SUCCESS, 0),
    (2, 8),
    (INVALID_POINTER, 1784),
    (INVALID_FLAG, 1004),
    (INVALID_NODE, 13),
    (NO_SUCH_NODE, 1168),
    (0x10, 183),
    (BUFFER_SMALL, 122),
    (0x1C, 6),
    (0x1D, 1015),
    (INVALID_DEVICE_ID, 13),
    (NO_SUCH_VALUE, 1168),
    (NO_SUCH_KEY, 2),
    (0x2F, 13),
    (0x30, 1062),
    (0x31, 1062),
    (0x32, 1062),
    (ACCESS_DENIED, 5),
    (0x34, 120),
    (INVALID_PROPERTY, 13),
    (NO_SUCH_INTERFACE, 1168),
    (0x38, 13),
];

/// Result of a function whose parts can fail.
pub fn code(result: Result<(), u32>) -> u32 {
    result.err().unwrap_or(SUCCESS)
}

#[unsafe(no_mangle)]
pub extern "system" fn CM_MapCrToWin32Err(code: u32, default: u32) -> u32 {
    ERRORS.iter().find(|e| e.0 == code).map_or(default, |e| e.1)
}
