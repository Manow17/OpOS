//! CryptQueryObject: opens what is in a file or in memory. OpOS knows
//! certificates, as bytes or as Base64; the rest (signed messages, lists,
//! PFX) is "no match", as anything unknown is on Windows.

use crate::context::{self, Kind, Node, Store};
use crate::out::Blob;
use crate::sys::*;
use crate::text;
use alloc::vec::Vec;
use core::ffi::c_void;
use core::ptr::null_mut;

const FROM_FILE: u32 = 1;
const FROM_BLOB: u32 = 2;
/// CERT_QUERY_CONTENT_CERT, and its flag.
const CERT: u32 = 1;
const CERT_FLAG: u32 = 1 << CERT;
/// CERT_QUERY_FORMAT_*, and their flags.
const BINARY: u32 = 1;
const BASE64: u32 = 2;

/// A whole file.
///
/// # Safety
/// `name` is null or a string.
unsafe fn read(name: *const u16) -> Result<Vec<u8>, u32> {
    const GENERIC_READ: u32 = 0x8000_0000;
    const FACILITY_WIN32: u32 = 0x8007_0000;
    const LARGEST: u64 = 64 << 20;
    // SAFETY: the caller's string; the handle and the buffer are ours.
    unsafe {
        let failed = || FACILITY_WIN32 | GetLastError() & 0xFFFF;
        let file = CreateFileW(name, GENERIC_READ, 1, 0, 3, 0, 0);
        if file == usize::MAX {
            return Err(failed());
        }
        let (mut size, mut n) = (0, 0);
        let mut result = Err(CRYPT_E_NO_MATCH);
        if GetFileSizeEx(file, &mut size) != 0 && size <= LARGEST {
            let mut data = alloc::vec![0; size as usize];
            result = if ReadFile(file, data.as_mut_ptr(), size as u32, &mut n, 0) != 0 { Ok(data) } else { Err(failed()) };
        }
        CloseHandle(file);
        result.map(|mut data| {
            data.truncate(n as usize);
            data
        })
    }
}

/// Puts a value where the caller wants it, if it does.
///
/// # Safety
/// `place` is null or the caller's.
unsafe fn tell<T>(place: *mut T, value: T) {
    if !place.is_null() {
        // SAFETY: the caller's word.
        unsafe { place.write_unaligned(value) };
    }
}

/// # Safety
/// `object` is what `from` says; the rest is null or the caller's.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptQueryObject(
    from: u32,
    object: *const c_void,
    contents: u32,
    formats: u32,
    _flags: u32,
    encoding: *mut u32,
    content: *mut u32,
    format: *mut u32,
    store: *mut *mut Store,
    message: *mut *mut c_void,
    out: *mut *mut Node,
) -> i32 {
    // SAFETY: the caller's word, for all of it.
    let open = || unsafe {
        tell(store, null_mut());
        tell(message, null_mut());
        tell(out, null_mut());
        let data = match from {
            FROM_FILE => read(object.cast())?,
            FROM_BLOB if !object.is_null() => object.cast::<Blob>().read_unaligned().bytes().to_vec(),
            _ => return Err(E_INVALIDARG),
        };
        if contents & CERT_FLAG == 0 {
            return Err(CRYPT_E_NO_MATCH);
        }
        let as_text = || text::from_base64(&data);
        let forms = [(BINARY, Some(data.clone())), (BASE64, as_text())];
        locked(|| {
            let found = forms.into_iter().filter(|f| formats & 1 << f.0 != 0).find_map(|(f, d)| Some((f, context::create(&d?, X509).ok()?)));
            let (form, node) = found.ok_or(CRYPT_E_NO_MATCH)?;
            tell(encoding, X509);
            tell(content, CERT);
            tell(format, form);
            if !store.is_null() {
                const ALWAYS: u32 = 4;
                let s = context::open(Kind::Memory);
                context::release(context::add(s, &(*node).shared, X509, ALWAYS)?);
                store.write(s);
            }
            if out.is_null() { context::release(node) } else { out.write(node) }
            Ok(())
        })
    };
    done(open())
}
