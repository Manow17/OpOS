//! Keys: AES's, which `BCryptEncrypt` takes, and RSA's public ones for
//! `BCryptVerifySignature`. RSA keys are neither made here nor brought with
//! their private half: STATUS_NOT_SUPPORTED.
//!
//! Measured on Windows: AES takes keys of 16 and 24 bytes, and of 32 or more,
//! of which it uses 32. A key has its own chaining mode and IV, which goes
//! on from call to call.
//!
//! Like hash objects, keys are in the process heap even if the program gives
//! memory for them.

use crate::provider::{Kind, Mode, exactly, is_name, resolve};
use crate::status::*;
use crate::{code, give, input, require};
use alloc::boxed::Box;
use alloc::vec::Vec;
use opos_crypto::aes::{Aes, BLOCK_LEN, Block};
use opos_crypto::rsa::PublicKey;
use opos_rtl::handle::{self, Object};
use opos_rtl::secret::Secret;

/// BCRYPT_KEY_DATA_BLOB_HEADER's magic number "KDBM" and version, and its
/// size.
const DATA_MAGIC: u32 = 0x4D42_444B;
const DATA_VERSION: u32 = 1;
const DATA_HEADER: usize = 12;

/// BCRYPT_RSAKEY_BLOB's magic number "RSA1", and its size: six numbers.
const RSA_MAGIC: u32 = 0x3141_5352;
const RSA_HEADER: usize = 24;

/// What Windows 11 asks for (it does not matter here).
pub(crate) fn aes_object_length(mode: Mode) -> usize {
    if mode == Mode::Gcm { 3262 } else { 654 }
}

#[derive(Clone)]
pub(crate) struct AesKey {
    pub(crate) secret: Secret,
    pub(crate) cipher: Aes,
    pub(crate) mode: Mode,
    /// Where the next call goes on if it brings no IV.
    pub(crate) iv: Block,
}

pub(crate) struct RsaKey {
    pub(crate) key: Box<PublicKey>,
    pub(crate) bits: usize,
    /// The blob it came in.
    blob: Vec<u8>,
}

pub(crate) enum Material {
    Aes(AesKey),
    Rsa(RsaKey),
}

/// What a key handle stands for.
pub(crate) struct KeyObject {
    /// The algorithm's handle it was made with.
    pub(crate) provider_handle: usize,
    pub(crate) material: Material,
}

impl Object for KeyObject {
    const MARK: u32 = u32::from_le_bytes(*b"KEY ");
}

impl KeyObject {
    pub(crate) fn get<'a>(h: usize) -> Result<&'a mut KeyObject, i32> {
        handle::get(h).ok_or(INVALID_HANDLE)
    }

    pub(crate) fn kind(&self) -> Kind {
        match &self.material {
            Material::Aes(aes) => Kind::Aes(aes.mode),
            Material::Rsa(_) => Kind::Rsa,
        }
    }
}

/// Checks the memory a program gives for an AES key: none, or enough.
fn check_memory(memory: *const u8, size: u32, mode: Mode) -> Result<(), i32> {
    if memory.is_null() {
        return require(size == 0);
    }
    if (size as usize) < aes_object_length(mode) { Err(BUFFER_TOO_SMALL) } else { Ok(()) }
}

/// The chaining mode of an algorithm that has symmetric keys.
fn aes_mode(algorithm: usize) -> Result<Mode, i32> {
    match resolve(algorithm)?.kind {
        Kind::Aes(mode) => Ok(mode),
        _ => Err(NOT_SUPPORTED),
    }
}

fn aes_key(algorithm: usize, mode: Mode, secret: &[u8]) -> Result<KeyObject, i32> {
    const LONGEST: usize = 32;
    let secret = &secret[..secret.len().min(LONGEST)];
    let cipher = Aes::new(secret).ok_or(INVALID_PARAMETER)?;
    let aes = AesKey { secret: secret.to_vec().into(), cipher, mode, iv: [0; BLOCK_LEN] };
    Ok(KeyObject { provider_handle: algorithm, material: Material::Aes(aes) })
}

/// # Safety
/// `out` is null or writable, `secret` null or readable for its size.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn BCryptGenerateSymmetricKey(algorithm: usize, out: *mut usize, memory: *mut u8, memory_len: u32, secret: *const u8, secret_len: u32, flags: u32) -> i32 {
    let generate = || {
        let mode = aes_mode(algorithm)?;
        require(!out.is_null() && flags == 0)?;
        check_memory(memory, memory_len, mode)?;
        // SAFETY: the caller's buffer.
        let key = aes_key(algorithm, mode, unsafe { input(secret, secret_len) }?)?;
        // SAFETY: checked above.
        unsafe { *out = handle::open(key) };
        Ok(())
    };
    code(generate())
}

#[unsafe(no_mangle)]
pub extern "system" fn BCryptDestroyKey(h: usize) -> i32 {
    if handle::close::<KeyObject>(h) { SUCCESS } else { INVALID_HANDLE }
}

/// A copy of a symmetric key with its mode and IV.
///
/// # Safety
/// `out` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn BCryptDuplicateKey(h: usize, out: *mut usize, memory: *mut u8, memory_len: u32, flags: u32) -> i32 {
    let duplicate = || {
        let key = KeyObject::get(h)?;
        let Material::Aes(aes) = &key.material else { return Err(NOT_SUPPORTED) };
        require(!out.is_null() && flags == 0)?;
        check_memory(memory, memory_len, aes.mode)?;
        let copy = KeyObject { provider_handle: key.provider_handle, material: Material::Aes(aes.clone()) };
        // SAFETY: the caller's variable.
        unsafe { *out = handle::open(copy) };
        Ok(())
    };
    code(duplicate())
}

// -------------------------------------------------------------- blobs ----

/// Whether a kind of blob is one of `names`.
///
/// # Safety
/// `kind` is null or a NUL-terminated string.
unsafe fn is_kind(kind: *const u16, names: &[&str]) -> bool {
    let is = |name: &&str| {
        let name: Vec<u16> = name.encode_utf16().chain([0]).collect();
        // SAFETY: the caller's string.
        unsafe { is_name(kind, &name, exactly) }
    };
    !kind.is_null() && names.iter().any(is)
}

/// BCRYPT_KEY_DATA_BLOB, the only one for symmetric keys.
const DATA_BLOB: [&str; 1] = ["KeyDataBlob"];
/// BCRYPT_RSAPUBLIC_BLOB, BCRYPT_PUBLIC_KEY_BLOB.
const PUBLIC_BLOBS: [&str; 2] = ["RSAPUBLICBLOB", "PUBLICBLOB"];

/// The little-endian numbers a blob starts with; it is long enough.
fn header<const N: usize>(blob: &[u8]) -> [u32; N] {
    let numbers = blob.as_chunks::<4>().0;
    core::array::from_fn(|i| u32::from_le_bytes(numbers[i]))
}

/// # Safety
/// `kind` is null or a NUL-terminated string, `out` is null or writable,
/// `blob` null or readable for its size.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn BCryptImportKey(algorithm: usize, _wrapping: usize, kind: *const u16, out: *mut usize, memory: *mut u8, memory_len: u32, blob: *const u8, blob_len: u32, flags: u32) -> i32 {
    let import = || {
        let mode = aes_mode(algorithm)?;
        require(!kind.is_null() && !out.is_null() && !blob.is_null() && flags == 0)?;
        // SAFETY: the caller's string.
        if !unsafe { is_kind(kind, &DATA_BLOB) } {
            return Err(NOT_SUPPORTED);
        }
        check_memory(memory, memory_len, mode)?;
        // SAFETY: the caller's buffer.
        let blob = unsafe { input(blob, blob_len) }?;
        if blob.len() < DATA_HEADER {
            return Err(BUFFER_TOO_SMALL);
        }
        let [magic, version, length] = header(blob);
        require(magic == DATA_MAGIC && version == DATA_VERSION)?;
        let secret = blob[DATA_HEADER..].get(..length as usize).ok_or(INVALID_PARAMETER)?;
        let key = aes_key(algorithm, mode, secret)?;
        // SAFETY: checked above.
        unsafe { *out = handle::open(key) };
        Ok(())
    };
    code(import())
}

/// An RSA key from its blob: the numbers of the header (magic number, bits,
/// and the bytes of the exponent, the modulus and two primes), then the
/// exponent and the modulus, highest byte first.
fn rsa_key(algorithm: usize, blob: &[u8]) -> Result<KeyObject, i32> {
    if blob.len() < RSA_HEADER {
        return Err(BAD_DATA);
    }
    let [magic, bits, exponent_len, modulus_len, prime1, prime2] = header(blob);
    let numbers = &blob[RSA_HEADER..];
    let split = numbers.split_at_checked(exponent_len as usize);
    let Some((exponent, modulus)) = split.filter(|(_, m)| m.len() == modulus_len as usize) else { return Err(BAD_DATA) };
    if magic != RSA_MAGIC || prime1 != 0 || prime2 != 0 {
        return Err(BAD_DATA);
    }
    let bits = bits as usize;
    require(bits.is_multiple_of(8) && bits == 8 * modulus.len())?;
    let key = Box::new(PublicKey::new(modulus, exponent).ok_or(INVALID_PARAMETER)?);
    let rsa = RsaKey { key, bits, blob: blob.to_vec() };
    Ok(KeyObject { provider_handle: algorithm, material: Material::Rsa(rsa) })
}

/// The public half of an RSA key.
///
/// # Safety
/// `kind` is null or a NUL-terminated string, `out` is null or writable,
/// `blob` null or readable for its size.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn BCryptImportKeyPair(algorithm: usize, _wrapping: usize, kind: *const u16, out: *mut usize, blob: *const u8, blob_len: u32, flags: u32) -> i32 {
    let import = || {
        if resolve(algorithm)?.kind != Kind::Rsa {
            return Err(NOT_SUPPORTED);
        }
        require(!kind.is_null() && !out.is_null() && !blob.is_null() && flags == 0)?;
        // SAFETY: the caller's string.
        if !unsafe { is_kind(kind, &PUBLIC_BLOBS) } {
            return Err(NOT_SUPPORTED);
        }
        // SAFETY: the caller's buffer.
        let key = rsa_key(algorithm, unsafe { input(blob, blob_len) }?)?;
        // SAFETY: checked above.
        unsafe { *out = handle::open(key) };
        Ok(())
    };
    code(import())
}

/// # Safety
/// `kind` is null or a NUL-terminated string, `out` is null or has room for
/// `size` bytes, `needed` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn BCryptExportKey(h: usize, _wrapping: usize, kind: *const u16, out: *mut u8, size: u32, needed: *mut u32, flags: u32) -> i32 {
    let export = || {
        let key = KeyObject::get(h)?;
        require(!kind.is_null() && flags == 0)?;
        // SAFETY: the caller's string.
        let is = |names: &[&str]| unsafe { is_kind(kind, names) };
        let blob = match &key.material {
            Material::Aes(aes) if is(&DATA_BLOB) => {
                let numbers = [DATA_MAGIC, DATA_VERSION, aes.secret.len() as u32];
                numbers.iter().flat_map(|n| n.to_le_bytes()).chain(aes.secret.iter().copied()).collect()
            }
            Material::Rsa(rsa) if is(&PUBLIC_BLOBS) => rsa.blob.clone(),
            _ => return Err(NOT_SUPPORTED),
        };
        // SAFETY: the caller's contract.
        unsafe { give(&blob, out, size, needed) }
    };
    code(export())
}
