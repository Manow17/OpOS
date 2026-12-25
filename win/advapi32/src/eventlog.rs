//! The event log: what programs report goes to the kernel's log, a line for
//! each event, where it can be read.

use crate::text::{astr, wstr};
use crate::{fail, server_is_here};
use alloc::string::String;
use alloc::vec::Vec;
use opos_rtl::handle::{self, Object};

const ERROR_INVALID_HANDLE: u32 = 6;
const ERROR_INVALID_PARAMETER: u32 = 87;
const RPC_S_SERVER_UNAVAILABLE: u32 = 1722;

/// A program's source of events.
struct Source {
    name: String,
}

impl Object for Source {
    const MARK: u32 = u32::from_le_bytes(*b"EvtL");
}

fn register(server: &[u16], source: &[u16]) -> usize {
    if source.is_empty() {
        return fail(ERROR_INVALID_PARAMETER) as usize;
    }
    if !server_is_here(server) {
        return fail(RPC_S_SERVER_UNAVAILABLE) as usize;
    }
    handle::open(Source { name: String::from_utf16_lossy(source) })
}

/// # Safety
/// The arguments are null or NUL-terminated strings.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegisterEventSourceW(server: *const u16, source: *const u16) -> usize {
    // SAFETY: the caller's strings.
    unsafe { register(wstr(server), wstr(source)) }
}

/// # Safety
/// The arguments are null or NUL-terminated strings.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegisterEventSourceA(server: *const u8, source: *const u8) -> usize {
    // SAFETY: the caller's strings.
    unsafe { register(&astr(server), &astr(source)) }
}

#[unsafe(no_mangle)]
pub extern "system" fn DeregisterEventSource(h: usize) -> i32 {
    if handle::close::<Source>(h) { 1 } else { fail(ERROR_INVALID_HANDLE) }
}

fn report(h: usize, kind: u16, event: u32, strings: impl Iterator<Item = String>) -> i32 {
    let Some(source) = handle::get::<Source>(h) else { return fail(ERROR_INVALID_HANDLE) };
    let kind = match kind {
        1 => "error",
        2 => "warning",
        8 => "audit success",
        16 => "audit failure",
        _ => "information",
    };
    let strings: Vec<String> = strings.collect();
    opos_dllrt::log(format_args!("event log: {}: {kind} {}: {}", source.name, event & 0xFFFF, strings.join(" | ")));
    1
}

/// # Safety
/// `strings` is null or has `count` NUL-terminated strings.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ReportEventW(
    h: usize,
    kind: u16,
    _category: u16,
    event: u32,
    _user: *const u8,
    count: u16,
    _data_size: u32,
    strings: *const *const u16,
    _data: *const u8,
) -> i32 {
    let count = if strings.is_null() { 0 } else { count.into() };
    // SAFETY: the caller's strings.
    report(h, kind, event, (0..count).map(|i| unsafe { String::from_utf16_lossy(wstr(*strings.add(i))) }))
}

/// # Safety
/// `strings` is null or has `count` NUL-terminated strings.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ReportEventA(
    h: usize,
    kind: u16,
    _category: u16,
    event: u32,
    _user: *const u8,
    count: u16,
    _data_size: u32,
    strings: *const *const u8,
    _data: *const u8,
) -> i32 {
    let count = if strings.is_null() { 0 } else { count.into() };
    // SAFETY: the caller's strings.
    report(h, kind, event, (0..count).map(|i| unsafe { String::from_utf16_lossy(&astr(*strings.add(i))) }))
}
