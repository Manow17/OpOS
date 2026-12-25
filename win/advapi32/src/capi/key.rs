//! Keys: symmetric ones, and RSA's public ones.
//!
//! Measured on Windows: an RC4 key of 40 bits gets 11 zero bytes behind it
//! ("salt") unless a flag says no. A key for AES from an MD5 or SHA-1 hash
//! is made longer as in HMAC, all others are the hash's first bytes.

use super::cipher::Cipher;
use super::hash::Hash;
use super::provider::Context;
use super::*;
use alloc::boxed::Box;
use alloc::vec;
use alloc::vec::Vec;
use opos_crypto::hash::{self, Algorithm};
use opos_crypto::rsa::PublicKey;
use opos_rtl::handle::{self, Object};
use opos_rtl::secret::Secret;

/// Flags for making keys.
const CRYPT_EXPORTABLE: u32 = 0x001;
const CRYPT_CREATE_SALT: u32 = 0x004;
const CRYPT_NO_SALT: u32 = 0x010;
const CRYPT_IPSEC_HMAC_KEY: u32 = 0x100;

/// The bytes a key of 40 bits is filled up with.
const SALT_LEN: usize = 11;
const RC4_40: usize = 5;
const RC4_KEYS: core::ops::RangeInclusive<usize> = RC4_40..=16;

/// Kinds of key blobs, and their version.
const PLAINTEXTKEYBLOB: u8 = 8;
const PUBLICKEYBLOB: u8 = 6;
const SIMPLEBLOB: u8 = 1;
const CUR_BLOB_VERSION: u8 = 2;
/// BLOBHEADER, and with the length that follows in PLAINTEXTKEYBLOB.
const HEADER: usize = 8;
const PLAIN_HEADER: usize = HEADER + 4;

/// An RSA key and the blob it came in.
#[derive(Clone)]
pub struct Rsa {
    pub key: Box<PublicKey>,
    blob: Vec<u8>,
}

#[derive(Clone)]
pub enum Material {
    Symmetric { secret: Secret, cipher: Cipher },
    /// Bytes for an HMAC, which RC2 keys are brought for; there is no RC2.
    ForHmac(Secret),
    Rsa(Rsa),
}

/// A key of a program.
#[derive(Clone)]
pub struct Key {
    id: u32,
    exportable: bool,
    /// Bytes of salt behind the secret.
    salt: usize,
    pub material: Material,
}

impl Object for Key {
    const MARK: u32 = u32::from_le_bytes(*b"KEY ");
}

impl Key {
    pub fn get<'a>(key: usize) -> Result<&'a mut Key, u32> {
        handle::get(key).ok_or(ERROR_INVALID_PARAMETER)
    }

    /// A symmetric key's bytes.
    pub fn secret(&self) -> Option<&[u8]> {
        match &self.material {
            Material::Symmetric { secret, .. } | Material::ForHmac(secret) => Some(secret),
            Material::Rsa(_) => None,
        }
    }

    /// A key of `secret`, whose length the caller has checked.
    fn symmetric(id: u32, secret: Secret, flags: u32) -> Result<Key, u32> {
        let salted = id == alg::RC4 && secret.len() == RC4_40 && flags & (CRYPT_NO_SALT | CRYPT_CREATE_SALT) == 0;
        let salt = if salted { SALT_LEN } else { 0 };
        let whole = Secret::from([&secret[..], &[0; SALT_LEN][..salt]].concat());
        let cipher = if id == alg::RC4 { Cipher::rc4(&whole) } else { Cipher::aes(&whole) };
        let material = Material::Symmetric { secret, cipher: cipher.ok_or(nte::BAD_LEN)? };
        Ok(Key { id, exportable: flags & CRYPT_EXPORTABLE != 0, salt, material })
    }
}

/// The bytes of an AES key.
fn aes_len(id: u32) -> Option<usize> {
    match id {
        alg::AES_128 => Some(16),
        alg::AES_192 => Some(24),
        alg::AES_256 => Some(32),
        _ => None,
    }
}

/// The length of a key to be made; the high half of `flags` can ask for one
/// in bits.
fn new_len(context: &Context, id: u32, flags: u32) -> Result<usize, u32> {
    const LOW: u32 = CRYPT_EXPORTABLE | CRYPT_CREATE_SALT | CRYPT_NO_SALT;
    let asked = flags >> 16;
    let len = match aes_len(id) {
        Some(len) if context.has_aes() => {
            require(asked == 0 || asked as usize == 8 * len, nte::BAD_FLAGS)?;
            len
        }
        None if id == alg::RC4 => {
            let (usual, most) = context.rc4_bits();
            let bits = if asked == 0 { usual } else { asked };
            require((40..=most).contains(&bits) && bits.is_multiple_of(8), nte::BAD_FLAGS)?;
            bits as usize / 8
        }
        _ => return Err(nte::BAD_ALGID),
    };
    require(flags & 0xFFFF & !LOW == 0, nte::BAD_FLAGS)?;
    Ok(len)
}

/// Hands a new key to the program.
///
/// # Safety
/// `out` is writable.
unsafe fn open(key: Key, out: *mut usize) -> Result<(), u32> {
    // SAFETY: the caller's variable.
    unsafe { *out = handle::open(key) };
    Ok(())
}

/// A random key. RSA keys cannot be made.
///
/// # Safety
/// `out` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptGenKey(context: usize, id: u32, flags: u32, out: *mut usize) -> i32 {
    let generate = || {
        let context = Context::get(context)?;
        require(!out.is_null(), ERROR_INVALID_PARAMETER)?;
        let mut secret = Secret::from(vec![0; new_len(context, id, flags)?]);
        opos_dllrt::gen_random(&mut secret).map_err(|_| nte::FAIL)?;
        // SAFETY: checked above.
        unsafe { open(Key::symmetric(id, secret, flags)?, out) }
    };
    done(generate())
}

/// The first bytes of a hash's value, or of what is made of it if that is
/// too short or, for AES, weak.
fn derived(function: Algorithm, value: &[u8], len: usize, for_aes: bool) -> Secret {
    const BLOCK: usize = 64;
    let is_old = matches!(function, Algorithm::Md5 | Algorithm::Sha1);
    let mut secret = Secret::from(value.to_vec());
    if for_aes && is_old {
        let part = |pad: u8| {
            let block: [u8; BLOCK] = core::array::from_fn(|i| pad ^ value.get(i).copied().unwrap_or(0));
            hash::hash(function, &block).as_bytes().to_vec()
        };
        secret = [part(0x36), part(0x5C)].concat().into();
    }
    secret.truncate(len);
    secret
}

/// # Safety
/// `out` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptDeriveKey(context: usize, id: u32, base: usize, flags: u32, out: *mut usize) -> i32 {
    let derive = || {
        let context = Context::get(context)?;
        let base = Hash::get(base)?;
        require(!out.is_null(), ERROR_INVALID_PARAMETER)?;
        let len = new_len(context, id, flags)?;
        let function = base.function().ok_or(nte::BAD_ALGID)?;
        let secret = derived(function, &Secret::from(base.finish()?), len, aes_len(id).is_some());
        // A hash can be shorter than the key.
        require(secret.len() == len, nte::BAD_LEN)?;
        // SAFETY: checked above.
        unsafe { open(Key::symmetric(id, secret, flags)?, out) }
    };
    done(derive())
}

#[unsafe(no_mangle)]
pub extern "system" fn CryptDestroyKey(key: usize) -> i32 {
    done(require(handle::close::<Key>(key), ERROR_INVALID_PARAMETER))
}

/// # Safety
/// `out` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptDuplicateKey(key: usize, reserved: *const u32, flags: u32, out: *mut usize) -> i32 {
    let duplicate = || {
        let key = Key::get(key)?;
        require(reserved.is_null() && flags == 0 && !out.is_null(), ERROR_INVALID_PARAMETER)?;
        // SAFETY: checked above.
        unsafe { open(key.clone(), out) }
    };
    done(duplicate())
}

/// The key pairs of a container: it has none.
#[unsafe(no_mangle)]
pub extern "system" fn CryptGetUserKey(context: usize, which: u32, _out: *mut usize) -> i32 {
    /// AT_KEYEXCHANGE, AT_SIGNATURE
    const PAIRS: core::ops::RangeInclusive<u32> = 1..=2;
    done(Context::get(context).and(Err(if PAIRS.contains(&which) { nte::NO_KEY } else { nte::BAD_KEY })))
}

// ----------------------------------------------------------------- blobs ----

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

/// The key of a PLAINTEXTKEYBLOB.
fn import_plain(context: &Context, id: u32, blob: &[u8], flags: u32) -> Result<Key, u32> {
    require(blob.len() >= PLAIN_HEADER, ERROR_INVALID_PARAMETER)?;
    let len = u32_at(blob, HEADER) as usize;
    let secret: Secret = blob[PLAIN_HEADER..].get(..len).ok_or(nte::BAD_DATA)?.to_vec().into();
    match aes_len(id) {
        Some(right) if context.has_aes() => {
            require(len == right, nte::BAD_LEN)?;
            Key::symmetric(id, secret, flags)
        }
        None if id == alg::RC4 => {
            require(RC4_KEYS.contains(&len), nte::BAD_LEN)?;
            Key::symmetric(id, secret, flags)
        }
        None if id == alg::RC2 => {
            if flags & CRYPT_IPSEC_HMAC_KEY != 0 {
                require(len >= 2, ERROR_INVALID_PARAMETER)?;
            } else {
                require(RC4_KEYS.contains(&len), nte::BAD_LEN)?;
            }
            Ok(Key { id, exportable: flags & CRYPT_EXPORTABLE != 0, salt: 0, material: Material::ForHmac(secret) })
        }
        _ => Err(nte::BAD_ALGID),
    }
}

/// The key of a PUBLICKEYBLOB: "RSA1", bits, exponent, modulus (its lowest
/// byte first).
fn import_public(id: u32, blob: &[u8]) -> Result<Key, u32> {
    const MODULUS: usize = HEADER + 12;
    require(matches!(id, alg::RSA_KEYX | alg::RSA_SIGN) && blob.len() > MODULUS && blob[HEADER..].starts_with(b"RSA1"), nte::BAD_DATA)?;
    let bits = u32_at(blob, HEADER + 4) as usize;
    let modulus = blob[MODULUS..].get(..bits.div_ceil(8)).ok_or(nte::BAD_DATA)?;
    let whole = blob[..MODULUS + modulus.len()].to_vec();
    let mut modulus = modulus.to_vec();
    modulus.reverse();
    let exponent = u32_at(blob, HEADER + 8).to_be_bytes();
    let key = PublicKey::new(&modulus, &exponent).ok_or(nte::BAD_DATA)?;
    Ok(Key { id, exportable: true, salt: 0, material: Material::Rsa(Rsa { key: Box::new(key), blob: whole }) })
}

/// # Safety
/// `blob` is null or has `size` readable bytes, `out` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptImportKey(context: usize, blob: *const u8, size: u32, _wrapping: usize, flags: u32, out: *mut usize) -> i32 {
    let import = || {
        let context = Context::get(context)?;
        require(!blob.is_null() && size as usize >= HEADER && !out.is_null(), ERROR_INVALID_PARAMETER)?;
        // SAFETY: the caller's buffer.
        let blob = unsafe { core::slice::from_raw_parts(blob, size as usize) };
        let (kind, version, id) = (blob[0], blob[1], u32_at(blob, 4));
        require(version == CUR_BLOB_VERSION, nte::BAD_VER)?;
        let key = match kind {
            PLAINTEXTKEYBLOB => import_plain(context, id, blob, flags)?,
            PUBLICKEYBLOB => import_public(id, blob)?,
            _ => return Err(nte::BAD_TYPE),
        };
        // SAFETY: checked above.
        unsafe { open(key, out) }
    };
    done(import())
}

/// # Safety
/// `size` is null or writable, `out` is null or has `*size` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptExportKey(key: usize, _wrapping: usize, kind: u32, _flags: u32, out: *mut u8, size: *mut u32) -> i32 {
    let export = || {
        let key = Key::get(key)?;
        let blob = match (u8::try_from(kind).map_err(|_| nte::BAD_TYPE)?, &key.material) {
            (PUBLICKEYBLOB, Material::Rsa(rsa)) => rsa.blob.clone(),
            (PUBLICKEYBLOB, _) => return Err(nte::BAD_KEY),
            (PLAINTEXTKEYBLOB, Material::Symmetric { secret, .. } | Material::ForHmac(secret)) => {
                require(key.exportable, nte::BAD_KEY_STATE)?;
                let mut blob = vec![PLAINTEXTKEYBLOB, CUR_BLOB_VERSION, 0, 0];
                blob.extend_from_slice(&key.id.to_le_bytes());
                blob.extend_from_slice(&(secret.len() as u32).to_le_bytes());
                blob.extend_from_slice(secret);
                blob
            }
            // Encrypted for another key, which needs that one.
            (SIMPLEBLOB, _) => return Err(nte::NO_KEY),
            _ => return Err(nte::BAD_TYPE),
        };
        // SAFETY: the caller's contract.
        unsafe { give(&blob, out, size) }
    };
    done(export())
}

// -------------------------------------------------------------- settings ----

/// Parameters of a key.
const KP_IV: u32 = 1;
const KP_SALT: u32 = 2;
const KP_PADDING: u32 = 3;
const KP_MODE: u32 = 4;
const KP_MODE_BITS: u32 = 5;
const KP_PERMISSIONS: u32 = 6;
const KP_ALGID: u32 = 7;
const KP_BLOCKLEN: u32 = 8;
const KP_KEYLEN: u32 = 9;

const PKCS5_PADDING: u32 = 1;
/// The segments of CFB, in bits.
const SEGMENT: u32 = 8;

/// # Safety
/// `size` is null or writable, `out` is null or has `*size` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptGetKeyParam(key: usize, which: u32, out: *mut u8, size: *mut u32, flags: u32) -> i32 {
    /// Encrypt, decrypt, read, write, MAC; and export.
    const PERMISSIONS: u32 = 0x3B;
    const CRYPT_EXPORT: u32 = 0x04;
    let param = || {
        let key = Key::get(key)?;
        require(flags == 0, nte::BAD_FLAGS)?;
        let aes = match &key.material {
            Material::Symmetric { cipher: Cipher::Aes(aes), .. } => Some(aes),
            _ => None,
        };
        let number = |n: u32| n.to_le_bytes().to_vec();
        let value = match which {
            KP_IV => aes.map_or_else(Vec::new, |a| a.iv().to_vec()),
            KP_SALT => vec![0; key.salt],
            KP_PADDING => number(aes.map_or(0, |_| PKCS5_PADDING)),
            KP_MODE => number(aes.map_or(0, |a| a.mode())),
            KP_MODE_BITS => number(aes.map_or(0, |a| if a.is_feedback() { SEGMENT } else { 0 })),
            KP_PERMISSIONS => number(PERMISSIONS | if key.exportable { CRYPT_EXPORT } else { 0 }),
            KP_ALGID => number(key.id),
            KP_BLOCKLEN => number(match &key.material {
                Material::Rsa(rsa) => 8 * rsa.key.len() as u32,
                _ => aes.map_or(0, |_| 8 * opos_crypto::aes::BLOCK_LEN as u32),
            }),
            KP_KEYLEN => number(match &key.material {
                Material::Rsa(rsa) => 8 * rsa.key.len() as u32,
                _ => 8 * key.secret().map_or(0, <[u8]>::len) as u32,
            }),
            _ => return Err(nte::BAD_TYPE),
        };
        // SAFETY: the caller's contract.
        unsafe { give(&value, out, size) }
    };
    done(param())
}

/// # Safety
/// `data` is null or points at what the parameter wants.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptSetKeyParam(key: usize, which: u32, data: *const u8, flags: u32) -> i32 {
    let set = || {
        let key = Key::get(key)?;
        require(!data.is_null(), ERROR_INVALID_PARAMETER)?;
        require(flags == 0, nte::BAD_FLAGS)?;
        let Material::Symmetric { cipher: Cipher::Aes(aes), .. } = &mut key.material else { return Err(nte::BAD_TYPE) };
        // SAFETY: a number of the program.
        let number = || unsafe { data.cast::<u32>().read_unaligned() };
        match which {
            KP_IV => {
                // SAFETY: a block of the program.
                aes.set_iv(unsafe { data.cast::<opos_crypto::aes::Block>().read() });
                Ok(())
            }
            KP_MODE => require(aes.set_mode(number()), nte::BAD_DATA),
            KP_PADDING => require(number() == PKCS5_PADDING, nte::BAD_DATA),
            KP_MODE_BITS => require(number() == SEGMENT, nte::BAD_DATA),
            KP_PERMISSIONS => Err(nte::BAD_DATA),
            KP_SALT => Err(nte::BAD_KEY),
            _ => Err(nte::BAD_TYPE),
        }
    };
    done(set())
}
