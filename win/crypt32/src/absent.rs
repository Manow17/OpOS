//! What is refused with an error that says so (ERROR_NOT_SUPPORTED): signed
//! and encrypted messages, PFX files, certificates of one's own, and data
//! protection. OpOS has no place yet where a user's keys are safe, so
//! CryptProtectData protects nothing rather than pretending to.

use crate::context::{Node, Store};
use crate::out::Blob;
use crate::sys::*;
use core::ffi::c_void;
use core::ptr::null_mut;

/// A refused function: its last error, and 0.
macro_rules! refused {
    ($($(#[$doc:meta])* $name:ident($($arg:ident: $kind:ty),*) -> $result:ty = $none:expr, $error:expr;)*) => {$(
        $(#[$doc])*
        #[unsafe(no_mangle)]
        pub extern "system" fn $name($($arg: $kind),*) -> $result {
            set_error($error);
            $none
        }
    )*};
}

refused! {
    PFXImportCertStore(_pfx: *const Blob, _password: *const u16, _flags: u32) -> *mut Store = null_mut(), ERROR_NOT_SUPPORTED;
    PFXExportCertStoreEx(_store: *mut Store, _pfx: *mut Blob, _password: *const u16, _para: *mut c_void, _flags: u32) -> i32 = 0, ERROR_NOT_SUPPORTED;
    CryptMsgOpenToDecode(_encoding: u32, _flags: u32, _kind: u32, _provider: usize, _recipient: usize, _stream: *mut c_void) -> *mut c_void = null_mut(), ERROR_NOT_SUPPORTED;
    CryptMsgOpenToEncode(_encoding: u32, _flags: u32, _kind: u32, _info: *const c_void, _oid: *const u8, _stream: *mut c_void) -> *mut c_void = null_mut(), ERROR_NOT_SUPPORTED;
    /// There is no message that could be meant.
    CryptMsgUpdate(_message: *mut c_void, _data: *const u8, _len: u32, _last: i32) -> i32 = 0, E_INVALIDARG;
    /// The same.
    CryptMsgGetParam(_message: *mut c_void, _kind: u32, _index: u32, _out: *mut c_void, _size: *mut u32) -> i32 = 0, E_INVALIDARG;
    CryptGetMessageCertificates(_encoding: u32, _provider: usize, _flags: u32, _signed: *const u8, _len: u32) -> *mut Store = null_mut(), ERROR_NOT_SUPPORTED;
    CryptVerifyDetachedMessageSignature(_para: *mut c_void, _signer: u32, _signature: *const u8, _len: u32, _count: u32, _parts: *const *const u8, _lens: *mut u32, _cert: *mut *mut Node) -> i32 = 0, ERROR_NOT_SUPPORTED;
    CryptProtectData(_in: *const Blob, _what: *const u16, _entropy: *const Blob, _reserved: *mut c_void, _prompt: *mut c_void, _flags: u32, _out: *mut Blob) -> i32 = 0, ERROR_NOT_SUPPORTED;
    CryptUnprotectData(_in: *const Blob, _what: *mut *mut u16, _entropy: *const Blob, _reserved: *mut c_void, _prompt: *mut c_void, _flags: u32, _out: *mut Blob) -> i32 = 0, ERROR_NOT_SUPPORTED;
    CryptProtectMemory(_data: *mut c_void, _len: u32, _flags: u32) -> i32 = 0, ERROR_NOT_SUPPORTED;
    CryptUnprotectMemory(_data: *mut c_void, _len: u32, _flags: u32) -> i32 = 0, ERROR_NOT_SUPPORTED;
    CertCreateSelfSignCertificate(_key: usize, _subject: *const Blob, _flags: u32, _provider: *const c_void, _algorithm: *const c_void, _from: *const c_void, _to: *const c_void, _extensions: *const c_void) -> *mut Node = null_mut(), ERROR_NOT_SUPPORTED;
    /// No certificate here has a private key.
    CryptAcquireCertificatePrivateKey(_cert: *const Node, _flags: u32, _para: *mut c_void, _key: *mut usize, _spec: *mut u32, _free: *mut i32) -> i32 = 0, CRYPT_E_NO_KEY_PROPERTY;
}

/// Closing no message is right; there is no other.
#[unsafe(no_mangle)]
pub extern "system" fn CryptMsgClose(message: *mut c_void) -> i32 {
    done(if message.is_null() { Ok(()) } else { Err(E_INVALIDARG) })
}
