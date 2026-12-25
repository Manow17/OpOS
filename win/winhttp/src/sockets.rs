//! Web sockets. There are none: WINHTTP_OPTION_UPGRADE_TO_WEB_SOCKET is
//! refused, so that no request can become one, and no handle is one.

use crate::headers::answers;
use crate::object::request;
use crate::sys::fail;
use opos_webclient::errors::{INVALID_HANDLE, INVALID_PARAMETER};

/// ERROR_INVALID_OPERATION: what Windows says of a request that has not
/// been upgraded.
const INVALID_OPERATION: u32 = 4317;

#[unsafe(no_mangle)]
pub extern "system" fn WinHttpWebSocketCompleteUpgrade(handle: usize, _context: usize) -> usize {
    fail(request(handle).and_then(|object| answers(object.as_request()?).map(|_| ())).err().unwrap_or(INVALID_OPERATION)) as usize
}

/// The error for a handle that cannot be a web socket's.
fn none(handle: usize) -> u32 {
    if handle == 0 { INVALID_PARAMETER } else { INVALID_HANDLE }
}

#[unsafe(no_mangle)]
pub extern "system" fn WinHttpWebSocketSend(socket: usize, _kind: u32, _data: usize, _len: u32) -> u32 {
    none(socket)
}

#[unsafe(no_mangle)]
pub extern "system" fn WinHttpWebSocketReceive(socket: usize, _to: usize, _len: u32, _got: usize, _kind: usize) -> u32 {
    none(socket)
}

#[unsafe(no_mangle)]
pub extern "system" fn WinHttpWebSocketShutdown(socket: usize, _status: u16, _reason: usize, _len: u32) -> u32 {
    none(socket)
}

#[unsafe(no_mangle)]
pub extern "system" fn WinHttpWebSocketClose(socket: usize, _status: u16, _reason: usize, _len: u32) -> u32 {
    none(socket)
}

#[unsafe(no_mangle)]
pub extern "system" fn WinHttpWebSocketQueryCloseStatus(socket: usize, _status: usize, _reason: usize, _len: u32, _used: usize) -> u32 {
    none(socket)
}
