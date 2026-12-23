//! WASAPI's own results (audioclient.h).

const fn failure(code: u32) -> i32 {
    (0x8889_0000 | code) as i32
}

pub const NOT_INITIALIZED: i32 = failure(0x01);
pub const ALREADY_INITIALIZED: i32 = failure(0x02);
pub const WRONG_ENDPOINT_TYPE: i32 = failure(0x03);
pub const DEVICE_INVALIDATED: i32 = failure(0x04);
pub const NOT_STOPPED: i32 = failure(0x05);
pub const BUFFER_TOO_LARGE: i32 = failure(0x06);
pub const OUT_OF_ORDER: i32 = failure(0x07);
pub const UNSUPPORTED_FORMAT: i32 = failure(0x08);
pub const INVALID_SIZE: i32 = failure(0x09);
pub const BUFFER_OPERATION_PENDING: i32 = failure(0x0B);
pub const EXCLUSIVE_MODE_NOT_ALLOWED: i32 = failure(0x0E);
pub const EVENTHANDLE_NOT_EXPECTED: i32 = failure(0x11);
pub const EVENTHANDLE_NOT_SET: i32 = failure(0x14);
pub const INVALID_DEVICE_PERIOD: i32 = failure(0x20);
pub const INVALID_STREAM_FLAG: i32 = failure(0x21);
pub const ENDPOINT_OFFLOAD_NOT_CAPABLE: i32 = failure(0x22);
pub const OFFLOAD_MODE_ONLY: i32 = failure(0x24);
pub const POST_VOLUME_LOOPBACK_UNSUPPORTED: i32 = failure(0x43);

/// A capture client has no packet now: a success.
pub const BUFFER_EMPTY: i32 = 0x0889_0001;
