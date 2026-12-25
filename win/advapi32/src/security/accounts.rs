//! Names of SIDs and SIDs of names. Other computers cannot be asked.
//!
//! Measured on Windows: the sizes asked for count the NUL, the ones handed
//! back do not; the size of a SID is only written if it did not fit.

use super::*;
use crate::text::{astr, w2a, wstr};
use crate::{fail, server_is_here, user};
use alloc::string::String;
use alloc::vec::Vec;
use opos_rtl::security::accounts::{Account, by_name, by_sid};

const RPC_S_SERVER_UNAVAILABLE: u32 = 1722;

/// A buffer for text and its size in characters.
struct Out<T> {
    buffer: *mut T,
    size: *mut u32,
}

impl<T: Copy + Default> Out<T> {
    /// Whether the text and its NUL fit.
    ///
    /// # Safety
    /// `size` is readable.
    unsafe fn fits(&self, text: &[T]) -> bool {
        // SAFETY: the caller's contract.
        text.len() < unsafe { *self.size } as usize
    }

    /// # Safety
    /// `size` is writable.
    unsafe fn ask(&self, text: &[T]) {
        // SAFETY: the caller's contract.
        unsafe { *self.size = text.len() as u32 + 1 };
    }

    /// # Safety
    /// The text fits; a null buffer is one of a program that wants none.
    unsafe fn put(&self, text: &[T]) {
        // SAFETY: the caller's contract.
        unsafe {
            *self.size = text.len() as u32;
            if !self.buffer.is_null() {
                self.buffer.copy_from_nonoverlapping(text.as_ptr(), text.len());
                self.buffer.add(text.len()).write(T::default());
            }
        }
    }
}

/// This computer's name.
fn computer() -> String {
    let mut name = [0; 16];
    let mut size = name.len() as u32;
    // SAFETY: the buffer is as long as stated.
    let known = unsafe { crate::nt::GetComputerNameW(name.as_mut_ptr(), &mut size) } != 0;
    if known { String::from_utf16_lossy(&name[..size as usize]) } else { String::new() }
}

/// # Safety
/// The pointers are those of a call of `LookupAccountSid`.
unsafe fn lookup_sid<T: Copy + Default>(server: &[u16], sid: *const u8, name: Out<T>, domain: Out<T>, usage: *mut u32, convert: fn(&str) -> Vec<T>) -> i32 {
    if !server_is_here(server) {
        return fail(RPC_S_SERVER_UNAVAILABLE);
    }
    let computer = computer();
    // SAFETY: the caller's SID, sizes and buffers.
    unsafe {
        let Some(sid) = sid_at(sid) else { return fail(ERROR_INVALID_PARAMETER) };
        let Some(Account { domain: its_domain, name: its_name, usage: kind }) = by_sid(sid, &computer, user::NAME) else { return fail(ERROR_NONE_MAPPED) };
        let (its_name, its_domain) = (convert(its_name), convert(its_domain));
        if !name.fits(&its_name) || !domain.fits(&its_domain) {
            name.ask(&its_name);
            domain.ask(&its_domain);
            return fail(ERROR_INSUFFICIENT_BUFFER);
        }
        name.put(&its_name);
        domain.put(&its_domain);
        *usage = kind;
    }
    1
}

/// # Safety
/// `sid` points at a SID; the buffers have room for as many characters as
/// their sizes say.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LookupAccountSidW(server: *const u16, sid: *const u8, name: *mut u16, name_size: *mut u32, domain: *mut u16, domain_size: *mut u32, usage: *mut u32) -> i32 {
    let (name, domain) = (Out { buffer: name, size: name_size }, Out { buffer: domain, size: domain_size });
    // SAFETY: the caller's contract.
    unsafe { lookup_sid(wstr(server), sid, name, domain, usage, |text| text.encode_utf16().collect()) }
}

/// # Safety
/// As for `LookupAccountSidW`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LookupAccountSidA(server: *const u8, sid: *const u8, name: *mut u8, name_size: *mut u32, domain: *mut u8, domain_size: *mut u32, usage: *mut u32) -> i32 {
    let (name, domain) = (Out { buffer: name, size: name_size }, Out { buffer: domain, size: domain_size });
    // SAFETY: the caller's contract.
    unsafe { lookup_sid(&astr(server), sid, name, domain, usage, ansi) }
}

fn ansi(text: &str) -> Vec<u8> {
    w2a(&text.encode_utf16().collect::<Vec<u16>>())
}

/// The SID of an account's name.
pub fn sid_of(name: &[u16]) -> Option<Vec<u8>> {
    by_name(&String::from_utf16_lossy(name), &computer(), user::NAME).map(|a| a.0)
}

/// # Safety
/// The pointers are those of a call of `LookupAccountName`.
unsafe fn lookup_name<T: Copy + Default>(server: &[u16], name: &[u16], sid: *mut u8, sid_size: *mut u32, domain: Out<T>, usage: *mut u32, convert: fn(&str) -> Vec<T>) -> i32 {
    if !server_is_here(server) {
        return fail(RPC_S_SERVER_UNAVAILABLE);
    }
    let computer = computer();
    let Some((its_sid, account)) = by_name(&String::from_utf16_lossy(name), &computer, user::NAME) else { return fail(ERROR_NONE_MAPPED) };
    let its_domain = convert(account.domain);
    // SAFETY: the caller's sizes and buffers.
    unsafe {
        if (*sid_size as usize) < its_sid.len() || !domain.fits(&its_domain) {
            *sid_size = its_sid.len() as u32;
            domain.ask(&its_domain);
            return fail(ERROR_INSUFFICIENT_BUFFER);
        }
        if !sid.is_null() {
            sid.copy_from_nonoverlapping(its_sid.as_ptr(), its_sid.len());
        }
        domain.put(&its_domain);
        *usage = account.usage;
    }
    1
}

/// # Safety
/// `name` is NUL-terminated; the buffers have room for as much as their
/// sizes say.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LookupAccountNameW(server: *const u16, name: *const u16, sid: *mut u8, sid_size: *mut u32, domain: *mut u16, domain_size: *mut u32, usage: *mut u32) -> i32 {
    let domain = Out { buffer: domain, size: domain_size };
    // SAFETY: the caller's contract.
    unsafe { lookup_name(wstr(server), wstr(name), sid, sid_size, domain, usage, |text| text.encode_utf16().collect()) }
}

/// # Safety
/// As for `LookupAccountNameW`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LookupAccountNameA(server: *const u8, name: *const u8, sid: *mut u8, sid_size: *mut u32, domain: *mut u8, domain_size: *mut u32, usage: *mut u32) -> i32 {
    let domain = Out { buffer: domain, size: domain_size };
    // SAFETY: the caller's contract.
    unsafe { lookup_name(&astr(server), &astr(name), sid, sid_size, domain, usage, ansi) }
}
