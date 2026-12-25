//! What opens a kind of file: AssocQueryString over the table the File
//! Manager uses (`desktop/applib`'s `assoc.rs`).
//!
//! OpOS has no associations in the registry, so what only a registry class
//! could tell is ERROR_NO_ASSOCIATION, and so is AssocQueryKey. The answers
//! for buffers are Windows 11's: without one, S_FALSE and the size with the
//! NUL; in one that is too small what fits and ERROR_INSUFFICIENT_BUFFER,
//! or nothing and E_POINTER with ASSOCF_NOTRUNCATE. The size given back
//! counts the NUL.

use crate::sys::hresult;
use crate::unit::{Unit, both, put_within};
use alloc::format;
use alloc::string::String;
use opos_applib::assoc::{self, Opener};
use opos_com::{E_INVALIDARG, E_POINTER, S_FALSE, S_OK};
use opos_shelltext::utf16;

const ERROR_INSUFFICIENT_BUFFER: u32 = 122;
const ERROR_NO_ASSOCIATION: u32 = 1155;

const ASSOCF_NOTRUNCATE: u32 = 0x20;

const ASSOCSTR_COMMAND: u32 = 1;
const ASSOCSTR_EXECUTABLE: u32 = 2;
const ASSOCSTR_FRIENDLYDOCNAME: u32 = 3;
const ASSOCSTR_FRIENDLYAPPNAME: u32 = 4;
/// ASSOCSTR_SHELLNEWVALUE, which no query answers.
const ASSOCSTR_SHELLNEWVALUE: u32 = 6;

both! {
    AssocQueryStringA AssocQueryStringW = query_string(flags: u32, what: u32, name: *const C, verb: *const C, to: *mut C, size: *mut u32) -> i32;
    AssocQueryKeyA AssocQueryKeyW = query_key(flags: u32, which: u32, name: *const C, verb: *const C, out: *mut usize) -> i32;
}

/// What is known of the extension `name` (`.txt`).
fn known(name: &str, what: u32) -> Option<String> {
    let opener = assoc::opener(&format!("x{name}"));
    let (program, title) = match opener {
        Opener::Run => ("%1", "%1"),
        Opener::Viewer => (assoc::VIEWER, "Image Viewer"),
        Opener::Notepad => (assoc::NOTEPAD, "Notepad"),
        Opener::Nothing => ("", ""),
    };
    match what {
        ASSOCSTR_FRIENDLYDOCNAME => Some(assoc::type_name(&format!("x{name}"))),
        _ if program.is_empty() => None,
        ASSOCSTR_COMMAND if opener == Opener::Run => Some(String::from("\"%1\" %*")),
        ASSOCSTR_COMMAND => Some(format!("{program} \"%1\"")),
        ASSOCSTR_EXECUTABLE => Some(String::from(program)),
        ASSOCSTR_FRIENDLYAPPNAME => Some(String::from(title)),
        _ => None,
    }
}

unsafe fn query_string<C: Unit>(flags: u32, what: u32, name: *const C, _verb: *const C, to: *mut C, size: *mut u32) -> i32 {
    // SAFETY: the caller's strings and buffer.
    unsafe {
        let name = String::from_utf16_lossy(&C::text(name));
        if name.is_empty() || size.is_null() || matches!(what, 0 | ASSOCSTR_SHELLNEWVALUE) {
            return E_INVALIDARG;
        }
        let units = size.read() as usize;
        put_within(to, units, &[]);
        let answer = if name.starts_with('.') { known(&name, what) } else { None };
        let Some(answer) = answer.map(|a| utf16(&a)) else { return hresult(ERROR_NO_ASSOCIATION) };
        size.write(answer.len() as u32 + 1);
        if to.is_null() {
            return S_FALSE;
        }
        if answer.len() >= units && flags & ASSOCF_NOTRUNCATE != 0 {
            return E_POINTER;
        }
        if put_within(to, units, &answer) { S_OK } else { hresult(ERROR_INSUFFICIENT_BUFFER) }
    }
}

/// There is no class in the registry whose key it could be.
unsafe fn query_key<C: Unit>(_flags: u32, _which: u32, name: *const C, _verb: *const C, out: *mut usize) -> i32 {
    if name.is_null() || out.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's pointer.
    unsafe { out.write(0) };
    hresult(ERROR_NO_ASSOCIATION)
}
