//! Hashes, HMAC and PBKDF2.
//!
//! Measured on Windows: a finished hash is an invalid handle until it is
//! destroyed, one made as reusable starts again; the digest's size must be
//! exact; only an algorithm opened for HMAC takes a key, and without one
//! its key is empty.
//!
//! Hash objects are in the process heap even if the program gives memory
//! for them (`BCRYPT_OBJECT_LENGTH`), of which only the size is checked.

use crate::provider::{Kind, Provider, REUSABLE_FLAG, resolve};
use crate::status::*;
use crate::{code, input, require};
use opos_crypto::hash::{Algorithm, Digest, Hash, Hmac, pbkdf2};
use opos_rtl::handle::{self, Object};

/// What Windows 11 asks for (it does not matter here).
pub(crate) fn object_length(algorithm: Algorithm, keyed: bool) -> usize {
    match algorithm.block_len() {
        64 if keyed => 422,
        64 => 326,
        _ if keyed => 678,
        _ => 422,
    }
}

/// A hash or HMAC in progress.
#[derive(Clone)]
enum State {
    Plain(Hash),
    Keyed(Hmac),
}

impl State {
    fn new(algorithm: Algorithm, key: Option<&[u8]>) -> State {
        match key {
            Some(key) => State::Keyed(Hmac::new(algorithm, key)),
            None => State::Plain(Hash::new(algorithm)),
        }
    }

    fn update(&mut self, data: &[u8]) {
        match self {
            State::Plain(h) => h.update(data),
            State::Keyed(h) => h.update(data),
        }
    }

    fn finish(self) -> Digest {
        match self {
            State::Plain(h) => h.finish(),
            State::Keyed(h) => h.finish(),
        }
    }
}

/// What a hash handle stands for.
#[derive(Clone)]
pub(crate) struct HashObject {
    pub(crate) provider: Provider,
    /// The handle it was made with.
    pub(crate) provider_handle: usize,
    digest_len: usize,
    /// None when it is finished.
    state: Option<State>,
    /// How it starts again, if it is reusable.
    start: Option<State>,
}

impl Object for HashObject {
    const MARK: u32 = u32::from_le_bytes(*b"HASH");
}

/// The state and digest length for an algorithm handle and a key.
///
/// # Safety
/// `key` is null or has `key_len` readable bytes.
unsafe fn start(provider: Provider, key: *const u8, key_len: u32) -> Result<(State, usize), i32> {
    let Kind::Hash(algorithm) = provider.kind else { return Err(NOT_SUPPORTED) };
    require(provider.keyed || (key.is_null() && key_len == 0))?;
    // SAFETY: the caller's buffer.
    let key = unsafe { input(key, key_len) }?;
    Ok((State::new(algorithm, provider.keyed.then_some(key)), algorithm.digest_len()))
}

/// Checks the memory a program gives for an object: none, or enough.
fn check_memory(object: *const u8, size: u32, provider: Provider) -> Result<(), i32> {
    let Kind::Hash(algorithm) = provider.kind else { return Err(NOT_SUPPORTED) };
    if object.is_null() {
        return require(size == 0);
    }
    if (size as usize) < object_length(algorithm, provider.keyed) { Err(BUFFER_TOO_SMALL) } else { Ok(()) }
}

/// Writes the digest to a buffer of exactly its size.
///
/// # Safety
/// `out` is null or has room for `size` bytes.
unsafe fn store(digest: &Digest, out: *mut u8, size: u32) -> Result<(), i32> {
    let digest = digest.as_bytes();
    require(!out.is_null() && size as usize == digest.len())?;
    // SAFETY: the caller's buffer.
    unsafe { core::ptr::copy_nonoverlapping(digest.as_ptr(), out, digest.len()) };
    Ok(())
}

/// The object of a hash handle.
fn object<'a>(h: usize) -> Result<&'a mut HashObject, i32> {
    handle::get(h).ok_or(INVALID_HANDLE)
}

/// # Safety
/// `out` is null or writable, `key` null or readable for `key_len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn BCryptCreateHash(algorithm: usize, out: *mut usize, memory: *mut u8, memory_len: u32, key: *const u8, key_len: u32, flags: u32) -> i32 {
    let create = || {
        let provider = resolve(algorithm)?;
        check_memory(memory, memory_len, provider)?;
        require(!out.is_null() && flags & !REUSABLE_FLAG == 0)?;
        // SAFETY: the caller's buffer.
        let (state, digest_len) = unsafe { start(provider, key, key_len) }?;
        let reusable = provider.reusable || flags & REUSABLE_FLAG != 0;
        let hash = HashObject { provider, provider_handle: algorithm, digest_len, start: reusable.then(|| state.clone()), state: Some(state) };
        // SAFETY: the caller's variable.
        unsafe { *out = handle::open(hash) };
        Ok(())
    };
    code(create())
}

/// # Safety
/// `data` has `len` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn BCryptHashData(h: usize, data: *const u8, len: u32, flags: u32) -> i32 {
    let update = || {
        let state = object(h)?.state.as_mut().ok_or(INVALID_HANDLE)?;
        require(flags == 0)?;
        // SAFETY: the caller's buffer.
        state.update(unsafe { input(data, len) }?);
        Ok(())
    };
    code(update())
}

/// # Safety
/// `out` has room for `size` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn BCryptFinishHash(h: usize, out: *mut u8, size: u32, flags: u32) -> i32 {
    let finish = || {
        let hash = object(h)?;
        if hash.state.is_none() {
            return Err(INVALID_HANDLE);
        }
        // An error leaves the hash as it is.
        require(!out.is_null() && size as usize == hash.digest_len && flags == 0)?;
        let state = core::mem::replace(&mut hash.state, hash.start.clone()).ok_or(INVALID_HANDLE)?;
        // SAFETY: the caller's buffer.
        unsafe { store(&state.finish(), out, size) }
    };
    code(finish())
}

/// A copy of a hash, which goes on from where it is.
///
/// # Safety
/// `out` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn BCryptDuplicateHash(h: usize, out: *mut usize, memory: *mut u8, memory_len: u32, flags: u32) -> i32 {
    let duplicate = || {
        let hash = object(h)?;
        require(!out.is_null() && flags == 0)?;
        check_memory(memory, memory_len, hash.provider)?;
        // SAFETY: the caller's variable.
        unsafe { *out = handle::open(hash.clone()) };
        Ok(())
    };
    code(duplicate())
}

#[unsafe(no_mangle)]
pub extern "system" fn BCryptDestroyHash(h: usize) -> i32 {
    if handle::close::<HashObject>(h) { SUCCESS } else { INVALID_PARAMETER }
}

/// A hash of one buffer in one call.
///
/// # Safety
/// The buffers are null or have their sizes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn BCryptHash(algorithm: usize, key: *const u8, key_len: u32, data: *const u8, len: u32, out: *mut u8, size: u32) -> i32 {
    let whole = || {
        // SAFETY: the caller's buffers.
        unsafe {
            let (mut state, _) = start(resolve(algorithm)?, key, key_len)?;
            state.update(input(data, len)?);
            store(&state.finish(), out, size)
        }
    };
    code(whole())
}

/// A key from a password, with the HMAC of an algorithm opened for it.
///
/// # Safety
/// The buffers are null or have their sizes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn BCryptDeriveKeyPBKDF2(prf: usize, password: *const u8, password_len: u32, salt: *const u8, salt_len: u32, iterations: u64, key: *mut u8, key_len: u32, flags: u32) -> i32 {
    let derive = || {
        require(iterations != 0 && !key.is_null() && key_len != 0 && flags == 0)?;
        // SAFETY: the caller's buffers.
        let (password, salt) = unsafe { (input(password, password_len)?, input(salt, salt_len)?) };
        let Ok(Provider { kind: Kind::Hash(algorithm), keyed: true, .. }) = resolve(prf) else { return Err(INVALID_HANDLE) };
        // SAFETY: the caller's buffer.
        let key = unsafe { core::slice::from_raw_parts_mut(key, key_len as usize) };
        pbkdf2(algorithm, password, salt, iterations, key);
        Ok(())
    };
    code(derive())
}
