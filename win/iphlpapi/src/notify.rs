//! NotifyIpInterfaceChange and CancelMibChangeNotify2.
//!
//! Measured on Windows 11 (`iphlpicmp.c`): with InitialNotification the
//! callback runs before the call returns, on the calling thread, with no
//! row and MibInitialNotification, once for each family asked for (twice
//! for AF_UNSPEC); another family is ERROR_INVALID_PARAMETER. Later
//! changes come on a thread of iphlpapi's: one callback for each
//! interface and family, MibParameterNotification, with the row's family,
//! LUID and index. CancelMibChangeNotify2 returns once no callback runs
//! or will; a null handle is ERROR_INVALID_HANDLE.

use crate::nt::{self, State};
use crate::*;
use alloc::boxed::Box;
use core::sync::atomic::{AtomicBool, Ordering};
use opos_winabi::afd as abi;

const MIB_PARAMETER_NOTIFICATION: u32 = 0;
const MIB_INITIAL_NOTIFICATION: u32 = 3;
/// MIB_IPINTERFACE_ROW's size.
const ROW: usize = 168;

type Callback = unsafe extern "system" fn(usize, *const u8, u32);

struct Watch {
    family: u16,
    callback: usize,
    context: usize,
    stop: AtomicBool,
    thread: usize,
    thread_id: u32,
    /// The change number when the watch was asked for: a change after it
    /// is told, even one before the thread starts.
    seen: u64,
}

unsafe extern "system" fn watcher(p: usize) -> u32 {
    // SAFETY: the watch lives until its thread has ended (Cancel waits).
    let w = unsafe { &*(p as *const Watch) };
    let mut seen = w.seen;
    while !w.stop.load(Ordering::Acquire) {
        let Some(now) = nt::wait_change(seen, 100) else { break };
        if now == seen || w.stop.load(Ordering::Acquire) {
            continue;
        }
        seen = now;
        let Some(s) = State::read() else { continue };
        // SAFETY: the program's callback, as it gave it.
        let cb: Callback = unsafe { core::mem::transmute(w.callback) };
        for i in &s.interfaces {
            for (f, on) in [(AF_INET as u16, i.flags & abi::IF_IPV4 != 0), (AF_INET6 as u16, i.flags & abi::IF_IPV6 != 0)] {
                if !on || (w.family != 0 && w.family != f) || w.stop.load(Ordering::Acquire) {
                    continue;
                }
                let mut row = [0u8; ROW];
                row[0..2].copy_from_slice(&f.to_le_bytes());
                row[8..16].copy_from_slice(&i.luid.to_le_bytes());
                row[16..20].copy_from_slice(&i.index.to_le_bytes());
                row[148..152].copy_from_slice(&interface_metric(i).to_le_bytes());
                let mtu = if is_loopback(i) { u32::MAX } else { i.mtu };
                row[152..156].copy_from_slice(&mtu.to_le_bytes());
                row[156] = u8::from(i.flags & abi::IF_UP != 0);
                // SAFETY: as above.
                unsafe { cb(w.context, row.as_ptr(), MIB_PARAMETER_NOTIFICATION) };
            }
        }
    }
    0
}

/// NotifyIpInterfaceChange.
///
/// # Safety
/// The pointers are the caller's.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NotifyIpInterfaceChange(family: u16, callback: usize, context: usize, initial: u8, handle: *mut usize) -> u32 {
    if callback == 0 || handle.is_null() {
        return ERROR_INVALID_PARAMETER;
    }
    if !matches!(u32::from(family), AF_UNSPEC | AF_INET | AF_INET6) {
        // SAFETY: the caller's handle, cleared (measured).
        unsafe { handle.write_unaligned(0) };
        return ERROR_INVALID_PARAMETER;
    }
    let seen = nt::change_now();
    if initial != 0 {
        // SAFETY: the program's callback.
        let cb: Callback = unsafe { core::mem::transmute(callback) };
        for _ in 0..(if family == 0 { 2 } else { 1 }) {
            // SAFETY: as above.
            unsafe { cb(context, core::ptr::null(), MIB_INITIAL_NOTIFICATION) };
        }
    }
    let w = Box::into_raw(Box::new(Watch { family, callback, context, stop: AtomicBool::new(false), thread: 0, thread_id: 0, seen }));
    let mut id = 0;
    // SAFETY: the watcher reads the watch, which outlives it.
    let t = unsafe { nt::CreateThread(0, 0, watcher, w as usize, 0, &mut id) };
    if t == 0 {
        // SAFETY: not started: ours again.
        drop(unsafe { Box::from_raw(w) });
        return ERROR_NOT_ENOUGH_MEMORY;
    }
    // SAFETY: ours until the program cancels it.
    unsafe {
        (*w).thread = t;
        (*w).thread_id = id;
        handle.write_unaligned(w as usize);
    }
    NO_ERROR
}

/// CancelMibChangeNotify2.
#[unsafe(no_mangle)]
pub extern "system" fn CancelMibChangeNotify2(handle: usize) -> u32 {
    if handle == 0 {
        return ERROR_INVALID_HANDLE;
    }
    // SAFETY: a handle NotifyIpInterfaceChange gave.
    let w = unsafe { Box::from_raw(handle as *mut Watch) };
    w.stop.store(true, Ordering::Release);
    // SAFETY: plain calls; a callback that cancels its own watch does not
    // wait for itself.
    unsafe {
        if nt::GetCurrentThreadId() != w.thread_id {
            nt::WaitForSingleObject(w.thread, u32::MAX);
            nt::CloseHandle(w.thread);
        } else {
            nt::CloseHandle(w.thread);
            // The thread still reads the watch: leave it.
            core::mem::forget(w);
        }
    }
    NO_ERROR
}
