//! Errors both DLLs have, by the names of winhttp.h.

pub const INVALID_HANDLE: u32 = 6;
pub const NOT_SUPPORTED: u32 = 50;
pub const INVALID_PARAMETER: u32 = 87;
pub const INSUFFICIENT_BUFFER: u32 = 122;
pub const TIMEOUT: u32 = 12002;
pub const INVALID_URL: u32 = 12005;
pub const UNRECOGNIZED_SCHEME: u32 = 12006;
pub const NAME_NOT_RESOLVED: u32 = 12007;
pub const INVALID_OPTION: u32 = 12009;
pub const OPTION_NOT_SETTABLE: u32 = 12011;
pub const OPERATION_CANCELLED: u32 = 12017;
pub const INCORRECT_HANDLE_TYPE: u32 = 12018;
pub const INCORRECT_HANDLE_STATE: u32 = 12019;
pub const CANNOT_CONNECT: u32 = 12029;
pub const CONNECTION_ERROR: u32 = 12030;
pub const RESEND_REQUEST: u32 = 12032;
pub const HEADER_NOT_FOUND: u32 = 12150;
pub const INVALID_SERVER_RESPONSE: u32 = 12152;
pub const INVALID_QUERY_REQUEST: u32 = 12154;
pub const HEADER_ALREADY_EXISTS: u32 = 12155;
pub const REDIRECT_FAILED: u32 = 12156;
/// What HTTPS gets: there is no TLS.
pub const SECURE_CHANNEL_ERROR: u32 = 12157;
