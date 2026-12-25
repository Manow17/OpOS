//! `BCryptEncrypt` and `BCryptDecrypt` with AES.
//!
//! Measured on Windows: the size is said even if the call then fails; an IV
//! of the program is changed for the next call, and without one the key's
//! own goes on; ECB takes none, GCM ignores it; padding is a whole block if
//! the data is whole blocks, and GCM has none.
//!
//! A tag that does not match is STATUS_AUTH_TAG_MISMATCH, and nothing of the
//! data is given out (Windows leaves it in the program's buffer). Encrypting
//! without a buffer gives the size only, and no tag, even for no data. GCM in
//! several calls (BCRYPT_AUTH_MODE_CHAIN_CALLS_FLAG) is
//! STATUS_NOT_SUPPORTED.

use crate::key::{AesKey, KeyObject, Material};
use crate::provider::Mode;
use crate::status::*;
use crate::{code, input, require};
use opos_crypto::aes::{self, BLOCK_LEN, Block};
use opos_crypto::gcm;
use opos_rtl::secret::Secret;

/// `BCRYPT_BLOCK_PADDING`. Windows ignores other flags here.
const BLOCK_PADDING: u32 = 1;

/// BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO.
#[repr(C)]
pub struct AuthInfo {
    pub size: u32,
    pub version: u32,
    pub nonce: *const u8,
    pub nonce_len: u32,
    pub data: *const u8,
    pub data_len: u32,
    pub tag: *mut u8,
    pub tag_len: u32,
    pub mac: *mut u8,
    pub mac_len: u32,
    pub data_total: u32,
    pub text_total: u64,
    pub flags: u32,
}

/// Its version, and the flags for data in several calls.
const AUTH_VERSION: u32 = 1;
const CHAIN_FLAGS: u32 = 3;

impl AuthInfo {
    /// Nonce, authenticated data and tag.
    ///
    /// # Safety
    /// The pointers are null or have their sizes; nothing else uses the tag
    /// meanwhile.
    unsafe fn parts(&self) -> Result<(&[u8], &[u8], &mut [u8]), i32> {
        require(self.size as usize == size_of::<AuthInfo>() && self.version == AUTH_VERSION)?;
        if self.flags & CHAIN_FLAGS != 0 {
            return Err(NOT_SUPPORTED);
        }
        let tag_len = self.tag_len as usize;
        require(!self.nonce.is_null() && self.nonce_len != 0)?;
        require(!self.tag.is_null() && (gcm::MIN_TAG_LEN..=gcm::TAG_LEN).contains(&tag_len))?;
        // SAFETY: the caller's contract.
        unsafe {
            let tag = core::slice::from_raw_parts_mut(self.tag, tag_len);
            Ok((input(self.nonce, self.nonce_len)?, input(self.data, self.data_len)?, tag))
        }
    }
}

/// The arguments the two functions share.
struct Call<'a> {
    key: &'a mut AesKey,
    text: &'a [u8],
    info: *const AuthInfo,
    iv: *mut u8,
    iv_len: u32,
    out: *mut u8,
    size: u32,
    done: *mut u32,
    padded: bool,
}

impl<'a> Call<'a> {
    /// # Safety
    /// The contract of `BCryptEncrypt`.
    unsafe fn new(h: usize, text: (*const u8, u32), info: *const AuthInfo, iv: (*mut u8, u32), out: (*mut u8, u32), done: *mut u32, flags: u32) -> Result<Call<'a>, i32> {
        let Material::Aes(key) = &mut KeyObject::get(h)?.material else { return Err(NOT_SUPPORTED) };
        require(!done.is_null() && (info.is_null() || key.mode == Mode::Gcm))?;
        // SAFETY: the caller's buffer.
        let text = unsafe { input(text.0, text.1) }?;
        Ok(Call { key, text, info, iv: iv.0, iv_len: iv.1, out: out.0, size: out.1, done, padded: flags & BLOCK_PADDING != 0 })
    }

    fn is_whole(&self) -> bool {
        self.text.len().is_multiple_of(BLOCK_LEN)
    }

    /// Whether the text must be whole blocks unless it gets padding.
    fn is_in_blocks(&self) -> bool {
        matches!(self.key.mode, Mode::Cbc | Mode::Ecb)
    }

    /// Says how long the result is.
    fn tell(&self, length: usize) -> Result<(), i32> {
        let length = u32::try_from(length).map_err(|_| INVALID_BUFFER_SIZE)?;
        // SAFETY: the caller's variable, checked in `new`.
        unsafe { *self.done = length };
        Ok(())
    }

    fn check_room(&self, length: usize) -> Result<(), i32> {
        if (self.size as usize) < length { Err(BUFFER_TOO_SMALL) } else { Ok(()) }
    }

    /// Writes the result.
    ///
    /// # Safety
    /// The contract of `BCryptEncrypt`; `check_room` has passed.
    unsafe fn store(&self, data: &[u8]) {
        if data.is_empty() {
            return;
        }
        // SAFETY: the caller's buffer, which is large enough.
        unsafe { self.out.copy_from_nonoverlapping(data.as_ptr(), data.len()) };
    }

    /// The authenticated mode's parameters.
    ///
    /// # Safety
    /// The contract of `BCryptEncrypt`.
    unsafe fn info(&self) -> Result<&'a AuthInfo, i32> {
        require(!self.padded)?;
        // SAFETY: the caller's structure.
        unsafe { self.info.as_ref() }.ok_or(INVALID_PARAMETER)
    }

    /// The IV to start with: the program's, or the key's.
    ///
    /// # Safety
    /// The contract of `BCryptEncrypt`.
    unsafe fn start(&self) -> Result<Block, i32> {
        if self.iv.is_null() {
            return Ok(self.key.iv);
        }
        require(self.key.mode != Mode::Ecb)?;
        if (self.iv_len as usize) < BLOCK_LEN {
            return Err(INVALID_BUFFER_SIZE);
        }
        // SAFETY: the caller's buffer.
        Ok(unsafe { self.iv.cast::<Block>().read() })
    }

    /// Keeps the IV for the next call.
    ///
    /// # Safety
    /// The contract of `BCryptEncrypt`; `start` has passed.
    unsafe fn go_on(&mut self, iv: Block) {
        self.key.iv = iv;
        if !self.iv.is_null() {
            // SAFETY: the caller's buffer.
            unsafe { self.iv.cast::<Block>().write(iv) };
        }
    }

    /// # Safety
    /// The contract of `BCryptEncrypt`.
    unsafe fn encrypt(mut self) -> Result<(), i32> {
        let length = self.text.len();
        let added = if self.padded { aes::padding(length) } else { 0 };
        self.tell(length + added)?;
        // SAFETY: the caller's contract, for every call below.
        unsafe {
            if self.key.mode == Mode::Gcm {
                let info = self.info()?;
                if self.out.is_null() {
                    return Ok(());
                }
                self.check_room(length)?;
                let (nonce, associated, tag) = info.parts()?;
                let mut data = Secret::from(self.text.to_vec());
                let right = gcm::encrypt(&self.key.cipher, nonce, associated, &mut data);
                tag.copy_from_slice(&right[..tag.len()]);
                self.store(&data);
                return Ok(());
            }
            if !self.padded && self.is_in_blocks() && !self.is_whole() {
                return Err(INVALID_BUFFER_SIZE);
            }
            if self.out.is_null() {
                return Ok(());
            }
            self.check_room(length + added)?;
            let mut iv = self.start()?;
            let mut data = Secret::from([self.text, &[added as u8; BLOCK_LEN][..added]].concat());
            let cipher = &self.key.cipher;
            match self.key.mode {
                Mode::Ecb => cipher.encrypt(data.as_chunks_mut().0),
                Mode::Cfb => cipher.encrypt_cfb8(&mut iv, &mut data),
                Mode::Cbc | Mode::Gcm => cipher.encrypt_cbc(&mut iv, data.as_chunks_mut().0),
            }
            self.store(&data);
            self.go_on(iv);
        }
        Ok(())
    }

    /// # Safety
    /// The contract of `BCryptDecrypt`.
    unsafe fn decrypt(mut self) -> Result<(), i32> {
        let length = self.text.len();
        self.tell(length)?;
        // SAFETY: the caller's contract, for every call below.
        unsafe {
            if self.key.mode == Mode::Gcm {
                let info = self.info()?;
                // Without data the tag is checked all the same (Windows does not).
                if self.out.is_null() && length != 0 {
                    return Ok(());
                }
                self.check_room(length)?;
                let (nonce, associated, tag) = info.parts()?;
                let mut data = Secret::from(self.text.to_vec());
                if !gcm::decrypt(&self.key.cipher, nonce, associated, &mut data, tag) {
                    return Err(AUTH_TAG_MISMATCH);
                }
                self.store(&data);
                return Ok(());
            }
            if (self.padded || self.is_in_blocks()) && !self.is_whole() {
                return Err(INVALID_BUFFER_SIZE);
            }
            if self.out.is_null() || length == 0 {
                return Ok(());
            }
            let mut iv = self.start()?;
            let mut data = Secret::from(self.text.to_vec());
            let cipher = &self.key.cipher;
            match self.key.mode {
                Mode::Ecb => cipher.decrypt(data.as_chunks_mut().0),
                Mode::Cfb => cipher.decrypt_cfb8(&mut iv, &mut data),
                Mode::Cbc | Mode::Gcm => cipher.decrypt_cbc(&mut iv, data.as_chunks_mut().0),
            }
            if self.padded {
                data.truncate(aes::unpadded(&data).ok_or(DATA_ERROR)?);
                self.tell(data.len())?;
            }
            self.check_room(data.len())?;
            self.store(&data);
            self.go_on(iv);
        }
        Ok(())
    }
}

/// # Safety
/// The buffers are null or have their sizes, `info` is null or a
/// BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO, `done` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn BCryptEncrypt(h: usize, text: *const u8, text_len: u32, info: *const AuthInfo, iv: *mut u8, iv_len: u32, out: *mut u8, size: u32, done: *mut u32, flags: u32) -> i32 {
    // SAFETY: the caller's contract.
    code(unsafe { Call::new(h, (text, text_len), info, (iv, iv_len), (out, size), done, flags).and_then(|call| call.encrypt()) })
}

/// # Safety
/// As for `BCryptEncrypt`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn BCryptDecrypt(h: usize, text: *const u8, text_len: u32, info: *const AuthInfo, iv: *mut u8, iv_len: u32, out: *mut u8, size: u32, done: *mut u32, flags: u32) -> i32 {
    // SAFETY: the caller's contract.
    code(unsafe { Call::new(h, (text, text_len), info, (iv, iv_len), (out, size), done, flags).and_then(|call| call.decrypt()) })
}
