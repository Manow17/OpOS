//! Encrypting and decrypting in the program's buffer.
//!
//! Measured on Windows: AES starts in CBC mode with an IV of zeros; what
//! follows goes on where the last call ended, until one that is said to be
//! the final one, which also adds (or takes off) the padding and starts
//! again. CFB has segments of 8 bits, and is padded as well.

use super::hash::Hash;
use super::key::{Key, Material};
use super::*;
use alloc::vec::Vec;
use opos_crypto::aes::{self, BLOCK_LEN, Block};
use opos_crypto::rc4::Rc4;

/// KP_MODE's values.
const CRYPT_MODE_CBC: u32 = 1;
const CRYPT_MODE_ECB: u32 = 2;
const CRYPT_MODE_CFB: u32 = 4;

/// An AES key with its mode, and how far it is.
#[derive(Clone)]
pub struct Aes {
    key: aes::Aes,
    mode: u32,
    iv: Block,
    /// The last block that was encrypted.
    before: Block,
}

impl Aes {
    pub fn iv(&self) -> &Block {
        &self.iv
    }

    pub fn set_iv(&mut self, iv: Block) {
        self.iv = iv;
        self.before = iv;
    }

    pub fn mode(&self) -> u32 {
        self.mode
    }

    pub fn is_feedback(&self) -> bool {
        self.mode == CRYPT_MODE_CFB
    }

    /// Changes the mode and starts again; false for a mode there is not.
    pub fn set_mode(&mut self, mode: u32) -> bool {
        let known = matches!(mode, CRYPT_MODE_CBC | CRYPT_MODE_ECB | CRYPT_MODE_CFB);
        if known {
            self.mode = mode;
            self.before = self.iv;
        }
        known
    }

    /// The data is whole blocks but in CFB mode.
    fn encrypt(&mut self, data: &mut [u8]) {
        match self.mode {
            CRYPT_MODE_CFB => self.key.encrypt_cfb8(&mut self.before, data),
            CRYPT_MODE_ECB => self.key.encrypt(data.as_chunks_mut().0),
            _ => self.key.encrypt_cbc(&mut self.before, data.as_chunks_mut().0),
        }
    }

    fn decrypt(&mut self, data: &mut [u8]) {
        match self.mode {
            CRYPT_MODE_CFB => self.key.decrypt_cfb8(&mut self.before, data),
            CRYPT_MODE_ECB => self.key.decrypt(data.as_chunks_mut().0),
            _ => self.key.decrypt_cbc(&mut self.before, data.as_chunks_mut().0),
        }
    }
}

/// A cipher with its key.
#[derive(Clone)]
pub enum Cipher {
    Aes(Aes),
    /// The state at the start, and the one now.
    Rc4 { start: Rc4, now: Rc4 },
}

impl Cipher {
    pub fn aes(key: &[u8]) -> Option<Cipher> {
        let key = aes::Aes::new(key)?;
        Some(Cipher::Aes(Aes { key, mode: CRYPT_MODE_CBC, iv: [0; BLOCK_LEN], before: [0; BLOCK_LEN] }))
    }

    pub fn rc4(key: Vec<u8>) -> Option<Cipher> {
        let start = Rc4::new(&key)?;
        Some(Cipher::Rc4 { now: start.clone(), start })
    }

    /// Starts again.
    fn restart(&mut self) {
        match self {
            Cipher::Aes(aes) => aes.before = aes.iv,
            Cipher::Rc4 { start, now } => now.clone_from(start),
        }
    }

    /// Whether data must be whole blocks unless padding is added.
    fn is_in_blocks(&self) -> bool {
        matches!(self, Cipher::Aes(aes) if !aes.is_feedback())
    }

    fn is_padded(&self) -> bool {
        matches!(self, Cipher::Aes(_))
    }
}

/// The cipher of a key that has one. RSA's public keys and the keys for an
/// HMAC encrypt nothing here.
fn cipher_of<'a>(key: usize) -> Result<&'a mut Cipher, u32> {
    match &mut Key::get(key)?.material {
        Material::Symmetric { cipher, .. } => Ok(cipher),
        Material::ForHmac(_) => Err(nte::BAD_ALGID),
        Material::Rsa(_) => Err(nte::BAD_KEY),
    }
}

/// Encrypts `*size` bytes in a buffer of `room` bytes; without one it only
/// says how many bytes there will be. A hash gets the data as it was.
///
/// # Safety
/// `size` is null or writable, `data` is null or has `room` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptEncrypt(key: usize, hash: usize, last: i32, flags: u32, data: *mut u8, size: *mut u32, room: u32) -> i32 {
    let encrypt = || {
        let cipher = cipher_of(key)?;
        require(!size.is_null(), ERROR_INVALID_PARAMETER)?;
        require(flags == 0, nte::BAD_FLAGS)?;
        let hash = if hash != 0 { Some(Hash::get(hash)?) } else { None };
        // SAFETY: the caller's variable.
        let length = unsafe { *size } as usize;
        let is_whole = length.is_multiple_of(BLOCK_LEN);
        let needed = match last != 0 && cipher.is_padded() {
            true => length + aes::padding(length),
            false if cipher.is_in_blocks() => length.next_multiple_of(BLOCK_LEN),
            false => length,
        };
        // SAFETY: as above.
        unsafe { *size = u32::try_from(needed).map_err(|_| nte::BAD_LEN)? };
        if data.is_null() {
            return Ok(());
        }
        require(is_whole || last != 0 || !cipher.is_in_blocks(), nte::BAD_DATA)?;
        require(room as usize >= needed, ERROR_MORE_DATA)?;
        // SAFETY: the caller's buffer, which is large enough.
        let data = unsafe { core::slice::from_raw_parts_mut(data, needed) };
        if let Some(hash) = hash {
            hash.update(&data[..length])?;
        }
        data[length..].fill((needed - length) as u8);
        match cipher {
            Cipher::Aes(aes) => aes.encrypt(data),
            Cipher::Rc4 { now, .. } => now.apply(data),
        }
        if last != 0 {
            cipher.restart();
        }
        Ok(())
    };
    done(encrypt())
}

/// Decrypts `*size` bytes. A hash gets the data as it is then.
///
/// # Safety
/// `size` is null or writable, `data` is null or has `*size` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptDecrypt(key: usize, hash: usize, last: i32, flags: u32, data: *mut u8, size: *mut u32) -> i32 {
    let decrypt = || {
        let cipher = cipher_of(key)?;
        require(!size.is_null() && !data.is_null(), ERROR_INVALID_PARAMETER)?;
        require(flags == 0, nte::BAD_FLAGS)?;
        let hash = if hash != 0 { Some(Hash::get(hash)?) } else { None };
        // SAFETY: the caller's variable and buffer.
        let data = unsafe { core::slice::from_raw_parts_mut(data, *size as usize) };
        require(!data.is_empty(), nte::BAD_LEN)?;
        let needs_blocks = cipher.is_in_blocks() || (last != 0 && cipher.is_padded());
        require(!needs_blocks || data.len().is_multiple_of(BLOCK_LEN), nte::BAD_DATA)?;
        match cipher {
            Cipher::Aes(aes) => aes.decrypt(data),
            Cipher::Rc4 { now, .. } => now.apply(data),
        }
        let mut length = data.len();
        if last != 0 {
            cipher.restart();
            if cipher.is_padded() {
                length = aes::unpadded(data).ok_or(nte::BAD_DATA)?;
            }
        }
        if let Some(hash) = hash {
            hash.update(&data[..length])?;
        }
        // SAFETY: the caller's variable.
        unsafe { *size = length as u32 };
        Ok(())
    };
    done(decrypt())
}
