//! OpOS's wsock32.dll: Winsock 1.1 for programs linked with wsock32.lib.
//! Its calls are ws2_32's (forwarders, see build.rs), except getsockopt,
//! setsockopt, recv and recvfrom, which Windows's wsock32 implements
//! itself (Winsock 1.1 numbers the IP-level options differently; OpOS has
//! no IP-level options yet, so these pass the call on as it is).

#![no_std]

use opos_dllmem as _;
use opos_dllrt as _;

// By ordinal (ws2_32's): the names are this DLL's own.
#[link(name = "ws2_32", kind = "raw-dylib")]
unsafe extern "system" {
    #[link_ordinal(7)]
    fn ws2_getsockopt(s: usize, level: i32, name: i32, val: *mut u8, len: *mut i32) -> i32;
    #[link_ordinal(21)]
    fn ws2_setsockopt(s: usize, level: i32, name: i32, val: *const u8, len: i32) -> i32;
    #[link_ordinal(16)]
    fn ws2_recv(s: usize, buf: *mut u8, len: i32, flags: i32) -> i32;
    #[link_ordinal(17)]
    fn ws2_recvfrom(s: usize, buf: *mut u8, len: i32, flags: i32, from: *mut u8, from_len: *mut i32) -> i32;
}

/// The DLL entry point.
#[unsafe(no_mangle)]
pub extern "system" fn DllMain(_module: usize, _reason: u32, _reserved: usize) -> i32 {
    1
}

/// # Safety
/// As ws2_32's getsockopt.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn getsockopt(s: usize, level: i32, name: i32, val: *mut u8, len: *mut i32) -> i32 {
    // SAFETY: passed on.
    unsafe { ws2_getsockopt(s, level, name, val, len) }
}

/// # Safety
/// As ws2_32's setsockopt.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn setsockopt(s: usize, level: i32, name: i32, val: *const u8, len: i32) -> i32 {
    // SAFETY: passed on.
    unsafe { ws2_setsockopt(s, level, name, val, len) }
}

/// # Safety
/// As ws2_32's recv.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn recv(s: usize, buf: *mut u8, len: i32, flags: i32) -> i32 {
    // SAFETY: passed on.
    unsafe { ws2_recv(s, buf, len, flags) }
}

/// # Safety
/// As ws2_32's recvfrom.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn recvfrom(s: usize, buf: *mut u8, len: i32, flags: i32, from: *mut u8, from_len: *mut i32) -> i32 {
    // SAFETY: passed on.
    unsafe { ws2_recvfrom(s, buf, len, flags, from, from_len) }
}
