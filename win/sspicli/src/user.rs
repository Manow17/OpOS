//! GetUserNameEx: the user's name in one of many forms, of which a computer
//! outside a domain knows one, `computer\user`.
//!
//! Measured: the size is that of the text without its NUL where it worked,
//! with it (ERROR_MORE_DATA) where the buffer was too small.

use alloc::vec::Vec;
use opos_shelltext::{Unit, ended};

const ERROR_INVALID_PARAMETER: u32 = 87;
const ERROR_MORE_DATA: u32 = 234;
/// No mapping between names was done.
const ERROR_NONE_MAPPED: u32 = 1332;

const NAME_SAM_COMPATIBLE: i32 = 2;
/// NameSurname, the last form.
const LAST_FORM: i32 = 14;

/// Room for a computer's or a user's name.
const NAME: usize = 257;

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn SetLastError(e: u32);
    fn GetComputerNameW(to: *mut u16, size: *mut u32) -> i32;
}

#[link(name = "advapi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetUserNameW(to: *mut u16, size: *mut u32) -> i32;
}

/// `computer\user`.
fn sam_name() -> Vec<u16> {
    let mut name = [0; NAME];
    let mut size = NAME as u32;
    // SAFETY: buffers of the sizes told; the computer's name is told
    // without its NUL, the user's with it.
    unsafe {
        GetComputerNameW(name.as_mut_ptr(), &mut size);
        let mut whole = name[..size as usize].to_vec();
        whole.push(u16::from(b'\\'));
        size = NAME as u32;
        GetUserNameW(name.as_mut_ptr(), &mut size);
        whole.extend(name[..size as usize].iter().take_while(|&&c| c != 0));
        whole
    }
}

opos_shelltext::both! {
    GetUserNameExA GetUserNameExW = user_name(form: i32, out: *mut C, size: *mut u32) -> u8;
}

/// # Safety
/// `size` holds how many units `out` takes; `out` may be null for none.
unsafe fn user_name<C: Unit>(form: i32, out: *mut C, size: *mut u32) -> u8 {
    let refuse = |e| {
        // SAFETY: a plain call.
        unsafe { SetLastError(e) };
        0
    };
    match form {
        NAME_SAM_COMPATIBLE => {}
        0..=LAST_FORM => return refuse(ERROR_NONE_MAPPED),
        _ => return refuse(ERROR_INVALID_PARAMETER),
    }
    let name = ended::<C>(&sam_name());
    // SAFETY: the caller's buffer of the size it says.
    unsafe {
        if out.is_null() || (size.read() as usize) < name.len() {
            size.write(name.len() as u32);
            return refuse(ERROR_MORE_DATA);
        }
        core::ptr::copy_nonoverlapping(name.as_ptr(), out, name.len());
        size.write(name.len() as u32 - 1);
    }
    1
}
