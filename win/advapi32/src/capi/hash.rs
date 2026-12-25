//! Hashes and HMAC, and what is signed with them.

use super::key::{Key, Material};
use super::provider::Context;
use super::*;
use alloc::vec::Vec;
use opos_crypto::hash::{Algorithm, Hash as Computation, Hmac};
use opos_rtl::handle::{self, Object};
use opos_rtl::secret::Secret;

/// CryptGetHashParam's and CryptSetHashParam's parameters.
const HP_ALGID: u32 = 1;
const HP_HASHVAL: u32 = 2;
const HP_HASHSIZE: u32 = 4;
const HP_HMAC_INFO: u32 = 5;

const ERROR_INVALID_HANDLE: u32 = 6;

/// MD5 and SHA-1 of the same, one after the other; only a value that the
/// program gives.
const SHAMD5_LEN: usize = 36;

#[derive(Clone)]
enum State {
    Plain(Computation),
    Keyed(Hmac),
    /// An HMAC whose hash function is not chosen yet.
    Chosen { key: Secret },
    /// SSL3 SHAMD5, whose value the program will set.
    Awaited,
    Value(Vec<u8>),
}

/// A hash of a program.
#[derive(Clone)]
pub struct Hash {
    id: u32,
    /// The function, and its digest's length.
    function: Option<Algorithm>,
    length: usize,
    state: State,
}

impl Object for Hash {
    const MARK: u32 = u32::from_le_bytes(*b"HASH");
}

/// The hash function of an ALG_ID in a context.
fn function(id: u32, has_sha2: bool) -> Option<Algorithm> {
    match id {
        alg::MD5 => Some(Algorithm::Md5),
        alg::SHA1 => Some(Algorithm::Sha1),
        alg::SHA_256 if has_sha2 => Some(Algorithm::Sha256),
        alg::SHA_384 if has_sha2 => Some(Algorithm::Sha384),
        alg::SHA_512 if has_sha2 => Some(Algorithm::Sha512),
        _ => None,
    }
}

impl Hash {
    pub fn get<'a>(hash: usize) -> Result<&'a mut Hash, u32> {
        handle::get(hash).ok_or(ERROR_INVALID_PARAMETER)
    }

    pub fn function(&self) -> Option<Algorithm> {
        self.function
    }

    pub fn update(&mut self, data: &[u8]) -> Result<(), u32> {
        match &mut self.state {
            State::Plain(hash) => hash.update(data),
            State::Keyed(hmac) => hmac.update(data),
            State::Chosen { .. } => return Err(nte::BAD_ALGID),
            State::Awaited => return Err(ERROR_INVALID_HANDLE),
            State::Value(_) => return Err(nte::BAD_HASH_STATE),
        }
        Ok(())
    }

    /// The value, after which nothing can be added.
    pub fn finish(&mut self) -> Result<Vec<u8>, u32> {
        let value = match &self.state {
            State::Plain(hash) => hash.clone().finish().as_bytes().to_vec(),
            State::Keyed(hmac) => hmac.clone().finish().as_bytes().to_vec(),
            State::Chosen { .. } => return Err(nte::BAD_ALGID),
            State::Awaited => return Err(nte::BAD_HASH_STATE),
            State::Value(value) => return Ok(value.clone()),
        };
        self.state = State::Value(value.clone());
        Ok(value)
    }
}

/// # Safety
/// `out` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptCreateHash(context: usize, id: u32, key: usize, flags: u32, out: *mut usize) -> i32 {
    let create = || {
        let context = Context::get(context)?;
        require(!out.is_null(), ERROR_INVALID_PARAMETER)?;
        require(flags == 0, nte::BAD_FLAGS)?;
        let hash = match (id, function(id, context.has_aes())) {
            (alg::HMAC, _) => {
                let key = Key::get(key).map_err(|_| nte::BAD_KEY)?.secret().ok_or(nte::BAD_KEY)?.to_vec().into();
                Hash { id, function: None, length: 0, state: State::Chosen { key } }
            }
            (alg::SSL3_SHAMD5, _) => Hash { id, function: None, length: SHAMD5_LEN, state: State::Awaited },
            (_, Some(function)) => {
                require(key == 0, nte::BAD_KEY)?;
                Hash { id, function: Some(function), length: function.digest_len(), state: State::Plain(Computation::new(function)) }
            }
            _ => return Err(nte::BAD_ALGID),
        };
        // SAFETY: the caller's variable.
        unsafe { *out = handle::open(hash) };
        Ok(())
    };
    done(create())
}

#[unsafe(no_mangle)]
pub extern "system" fn CryptDestroyHash(hash: usize) -> i32 {
    done(require(handle::close::<Hash>(hash), ERROR_INVALID_PARAMETER))
}

/// # Safety
/// `out` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptDuplicateHash(hash: usize, reserved: *const u32, flags: u32, out: *mut usize) -> i32 {
    let duplicate = || {
        let hash = Hash::get(hash)?;
        require(reserved.is_null() && flags == 0 && !out.is_null(), ERROR_INVALID_PARAMETER)?;
        // SAFETY: the caller's variable.
        unsafe { *out = handle::open(hash.clone()) };
        Ok(())
    };
    done(duplicate())
}

/// # Safety
/// `data` is null or has `size` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptHashData(hash: usize, data: *const u8, size: u32, flags: u32) -> i32 {
    /// The user would be asked for the data; a program that says so gives
    /// it all the same.
    const CRYPT_USERDATA: u32 = 1;
    let add = || {
        let hash = Hash::get(hash)?;
        require(flags & !CRYPT_USERDATA == 0, nte::BAD_FLAGS)?;
        require(!data.is_null() || size == 0, nte::BAD_DATA)?;
        // SAFETY: the caller's buffer.
        hash.update(if size == 0 { &[] } else { unsafe { core::slice::from_raw_parts(data, size as usize) } })
    };
    done(add())
}

/// Adds the bytes of a key.
#[unsafe(no_mangle)]
pub extern "system" fn CryptHashSessionKey(hash: usize, key: usize, flags: u32) -> i32 {
    /// What the providers for AES and RC4 do anyway: their keys are bytes.
    const CRYPT_LITTLE_ENDIAN: u32 = 1;
    let add = || {
        let hash = Hash::get(hash)?;
        require(flags & !CRYPT_LITTLE_ENDIAN == 0, nte::BAD_FLAGS)?;
        hash.update(Key::get(key)?.secret().ok_or(nte::BAD_KEY)?)
    };
    done(add())
}

/// # Safety
/// `size` is null or writable, `out` is null or has `*size` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptGetHashParam(hash: usize, which: u32, out: *mut u8, size: *mut u32, flags: u32) -> i32 {
    let param = || {
        let hash = Hash::get(hash)?;
        require(!size.is_null(), ERROR_INVALID_PARAMETER)?;
        require(flags == 0, nte::BAD_FLAGS)?;
        let number = |n: u32| n.to_le_bytes().to_vec();
        let value = match which {
            HP_ALGID => number(hash.id),
            HP_HASHSIZE => number(hash.length as u32),
            HP_HASHVAL if out.is_null() => {
                // Only the size is asked for; the hash can go on.
                // SAFETY: the caller's variable.
                unsafe { *size = hash.length as u32 };
                return Ok(());
            }
            HP_HASHVAL => {
                // SAFETY: the caller's variable.
                let room = unsafe { *size } as usize;
                if room < hash.length {
                    // SAFETY: as above.
                    unsafe { *size = hash.length as u32 };
                    return Err(ERROR_MORE_DATA);
                }
                hash.finish()?
            }
            _ => return Err(nte::BAD_TYPE),
        };
        // SAFETY: the caller's contract.
        unsafe { give(&value, out, size) }
    };
    done(param())
}

/// HMAC_INFO.
#[repr(C)]
struct HmacInfo {
    id: u32,
    inner: *const u8,
    inner_size: u32,
    outer: *const u8,
    outer_size: u32,
}

/// Sets the value of a hash, or the hash function of an HMAC. Other
/// strings than those of RFC 2104 for the HMAC are refused.
///
/// # Safety
/// `data` is null or points at what the parameter wants.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptSetHashParam(hash: usize, which: u32, data: *const u8, flags: u32) -> i32 {
    let set = || {
        let hash = Hash::get(hash)?;
        require(!data.is_null(), ERROR_INVALID_PARAMETER)?;
        require(flags == 0, nte::BAD_FLAGS)?;
        match (which, &hash.state) {
            (HP_HASHVAL | HP_HMAC_INFO, State::Value(_)) => Err(nte::BAD_HASH_STATE),
            (HP_HASHVAL, _) if hash.length > 0 => {
                // SAFETY: as many bytes as the hash is long.
                let value = unsafe { core::slice::from_raw_parts(data, hash.length) };
                hash.state = State::Value(value.to_vec());
                Ok(())
            }
            (HP_HMAC_INFO, State::Chosen { key }) => {
                // SAFETY: the caller's structure.
                let info = unsafe { data.cast::<HmacInfo>().read_unaligned() };
                let function = function(info.id, true).ok_or(nte::BAD_ALGID)?;
                let usual = info.inner.is_null() && info.inner_size == 0 && info.outer.is_null() && info.outer_size == 0;
                require(usual, nte::BAD_DATA)?;
                hash.state = State::Keyed(Hmac::new(function, key));
                hash.function = Some(function);
                hash.length = function.digest_len();
                Ok(())
            }
            _ => Err(nte::BAD_TYPE),
        }
    };
    done(set())
}

// ------------------------------------------------------------ signatures ----

/// There are no private keys to sign with.
#[unsafe(no_mangle)]
pub extern "system" fn CryptSignHashW(hash: usize, _key: u32, _description: *const u16, _flags: u32, _signature: *mut u8, _size: *mut u32) -> i32 {
    done(Hash::get(hash).and(Err(nte::BAD_KEYSET)))
}

/// As for [`CryptSignHashW`].
#[unsafe(no_mangle)]
pub extern "system" fn CryptSignHashA(hash: usize, _key: u32, _description: *const u8, _flags: u32, _signature: *mut u8, _size: *mut u32) -> i32 {
    done(Hash::get(hash).and(Err(nte::BAD_KEYSET)))
}

/// Checks an RSA signature (PKCS #1 v1.5, its lowest byte first). It
/// succeeds only if the signature is right.
///
/// # Safety
/// `signature` is null or has `size` readable bytes.
unsafe fn verify(hash: usize, signature: *const u8, size: u32, key: usize, flags: u32) -> Result<(), u32> {
    let hash = Hash::get(hash)?;
    let key = Key::get(key)?;
    require(!signature.is_null(), ERROR_INVALID_PARAMETER)?;
    require(flags == 0, nte::BAD_FLAGS)?;
    let Material::Rsa(rsa) = &key.material else { return Err(nte::BAD_KEY) };
    // An HMAC has a hash function too, but is not signed.
    let (true, Some(function)) = (hash.id != alg::HMAC, hash.function) else { return Err(nte::BAD_ALGID) };
    let digest = hash.finish()?;
    // SAFETY: the caller's buffer.
    let mut signature = unsafe { core::slice::from_raw_parts(signature, size as usize) }.to_vec();
    signature.reverse();
    require(rsa.key.verifies(function, &digest, &signature), nte::BAD_SIGNATURE)
}

/// # Safety
/// `signature` is null or has `size` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptVerifySignatureW(hash: usize, signature: *const u8, size: u32, key: usize, _description: *const u16, flags: u32) -> i32 {
    // SAFETY: the caller's contract.
    done(unsafe { verify(hash, signature, size, key, flags) })
}

/// # Safety
/// `signature` is null or has `size` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptVerifySignatureA(hash: usize, signature: *const u8, size: u32, key: usize, _description: *const u8, flags: u32) -> i32 {
    // SAFETY: the caller's contract.
    done(unsafe { verify(hash, signature, size, key, flags) })
}
