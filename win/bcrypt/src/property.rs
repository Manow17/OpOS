//! `BCryptGetProperty` and `BCryptSetProperty`.
//!
//! Measured on Windows: names are exact; a null buffer asks for the size; a
//! hash object or a key has other properties than its algorithm. Only AES's
//! chaining mode and a key's IV can be set: a pseudo-handle answers
//! STATUS_ACCESS_DENIED, a hash algorithm and RSA STATUS_INVALID_HANDLE, the
//! others STATUS_NOT_SUPPORTED.

use crate::hash::{HashObject, object_length};
use crate::key::{KeyObject, Material, aes_object_length};
use crate::provider::{Kind, Mode, Provider, exactly, is_name, is_pseudo, resolve};
use crate::status::*;
use crate::{code, give, require};
use alloc::vec::Vec;
use opos_crypto::aes::{BLOCK_LEN, Block};
use opos_crypto::hash::Algorithm;
use opos_rtl::handle;

#[derive(Clone, Copy)]
enum Property {
    AlgorithmName,
    ProviderHandle,
    ObjectLength,
    DigestLength,
    HashBlockLength,
    IsKeyed,
    OidList,
    PrimitiveType,
    BlockLength,
    BlockSizeList,
    MessageBlockLength,
    ChainingMode,
    Iv,
    KeyLength,
    KeyLengths,
    KeyStrength,
    AuthTagLength,
    SignatureLength,
    PaddingSchemes,
}

const PROPERTIES: [(&str, Property); 19] = [
    ("AlgorithmName", Property::AlgorithmName),
    ("ProviderHandle", Property::ProviderHandle),
    ("ObjectLength", Property::ObjectLength),
    ("HashDigestLength", Property::DigestLength),
    ("HashBlockLength", Property::HashBlockLength),
    ("IsKeyedHash", Property::IsKeyed),
    ("HashOIDList", Property::OidList),
    ("PrimitiveType", Property::PrimitiveType),
    ("BlockLength", Property::BlockLength),
    ("BlockSizeList", Property::BlockSizeList),
    ("MessageBlockLength", Property::MessageBlockLength),
    ("ChainingMode", Property::ChainingMode),
    ("IV", Property::Iv),
    ("KeyLength", Property::KeyLength),
    ("KeyLengths", Property::KeyLengths),
    ("KeyStrength", Property::KeyStrength),
    ("AuthTagLength", Property::AuthTagLength),
    ("SignatureLength", Property::SignatureLength),
    ("PaddingSchemes", Property::PaddingSchemes),
];

/// The hash's object identifier in DER.
fn oid(algorithm: Algorithm) -> &'static [u8] {
    match algorithm {
        // 1.2.840.113549.2.5
        Algorithm::Md5 => &[0x06, 0x08, 0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x02, 0x05],
        // 1.3.14.3.2.26
        Algorithm::Sha1 => &[0x06, 0x05, 0x2B, 0x0E, 0x03, 0x02, 0x1A],
        // 2.16.840.1.101.3.4.2.1 to 3
        Algorithm::Sha256 => &[0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x01],
        Algorithm::Sha384 => &[0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x02],
        Algorithm::Sha512 => &[0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x03],
    }
}

/// BCRYPT_OID_LIST as it will lie at the address `at`: the count and a
/// pointer, two BCRYPT_OIDs (length and pointer), then their bytes. The
/// first has the NULL parameters of an AlgorithmIdentifier behind it. An
/// HMAC has none.
fn oid_list(algorithm: Algorithm, keyed: bool, at: usize) -> Vec<u8> {
    const NULL: [u8; 2] = [0x05, 0x00];
    const BYTES: usize = 3 * 16;
    if keyed {
        return [0usize, at + 16].iter().flat_map(|w| w.to_le_bytes()).collect();
    }
    let oid = oid(algorithm);
    let long = oid.len() + NULL.len();
    let words = [2, at + 16, long, at + BYTES, oid.len(), at + BYTES + long];
    let mut list: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
    list.extend([oid, &NULL, oid].concat());
    list
}

fn numbers(numbers: &[usize]) -> Vec<u8> {
    numbers.iter().flat_map(|&n| (n as u32).to_le_bytes()).collect()
}

fn string(text: &[u16]) -> Vec<u8> {
    text.iter().flat_map(|c| c.to_le_bytes()).collect()
}

/// What data must be a multiple of in a chaining mode.
fn message_block(mode: Mode) -> usize {
    match mode {
        Mode::Cbc | Mode::Ecb => BLOCK_LEN,
        Mode::Cfb | Mode::Gcm => 1,
    }
}

/// The value of a property that a cipher and its keys have.
fn cipher_value(mode: Mode, property: Property) -> Option<Vec<u8>> {
    match property {
        Property::ChainingMode => Some(string(mode.name())),
        Property::BlockLength => Some(numbers(&[BLOCK_LEN])),
        Property::MessageBlockLength => Some(numbers(&[message_block(mode)])),
        _ => None,
    }
}

/// The value of a property of AES or RSA; lengths are the least, the most
/// and the step.
fn algorithm_value(kind: Kind, property: Property) -> Option<Vec<u8>> {
    /// BCRYPT_SUPPORTED_PAD_PKCS1_SIG
    const PKCS1_SIGNATURES: usize = 4;
    match (kind, property) {
        (Kind::Aes(mode), Property::ObjectLength) => Some(numbers(&[aes_object_length(mode)])),
        (Kind::Aes(_), Property::BlockSizeList) => Some(numbers(&[BLOCK_LEN])),
        (Kind::Aes(_), Property::KeyLengths) => Some(numbers(&[128, 256, 64])),
        (Kind::Aes(Mode::Gcm), Property::AuthTagLength) => Some(numbers(&[12, 16, 1])),
        (Kind::Aes(mode), _) => cipher_value(mode, property),
        (Kind::Rsa, Property::KeyLengths) => Some(numbers(&[512, 16384, 8])),
        (Kind::Rsa, Property::PaddingSchemes) => Some(numbers(&[PKCS1_SIGNATURES])),
        _ => None,
    }
}

/// The value of a property of a key.
fn key_value(key: &KeyObject, property: Property) -> Option<Vec<u8>> {
    let kind = key.kind();
    match (&key.material, property) {
        (_, Property::AlgorithmName) => Some(string(kind.name())),
        (_, Property::PrimitiveType) => Some(numbers(&[kind.interface() as usize])),
        (_, Property::ProviderHandle) => Some(key.provider_handle.to_le_bytes().to_vec()),
        (Material::Aes(aes), Property::KeyLength | Property::KeyStrength) => Some(numbers(&[8 * aes.secret.len()])),
        (Material::Aes(aes), Property::Iv) => Some(aes.iv.to_vec()),
        (Material::Aes(aes), _) => cipher_value(aes.mode, property),
        (Material::Rsa(rsa), Property::KeyLength | Property::KeyStrength) => Some(numbers(&[rsa.bits])),
        (Material::Rsa(rsa), Property::BlockLength | Property::SignatureLength) => Some(numbers(&[rsa.key.len()])),
        (Material::Rsa(_), _) => None,
    }
}

/// The value of a property for a buffer at the address `at`. `h` is an
/// algorithm, or a hash object of it.
fn value(h: usize, provider: Provider, is_object: bool, property: Property, at: usize) -> Option<Vec<u8>> {
    let number = |n: usize| Some(numbers(&[n]));
    match (property, provider.kind) {
        (Property::AlgorithmName, kind) => Some(string(kind.name())),
        (Property::ProviderHandle, _) => Some(h.to_le_bytes().to_vec()),
        (Property::PrimitiveType, kind) => number(kind.interface() as usize),
        (_, Kind::Aes(_) | Kind::Rsa | Kind::Rng) => algorithm_value(provider.kind, property),
        (Property::ObjectLength, Kind::Hash(a)) if !is_object => number(object_length(a, provider.keyed)),
        (Property::HashBlockLength, Kind::Hash(a)) if !is_object => number(a.block_len()),
        (Property::DigestLength, Kind::Hash(a)) => number(a.digest_len()),
        (Property::IsKeyed, _) => number(provider.keyed.into()),
        (Property::OidList, Kind::Hash(a)) => Some(oid_list(a, provider.keyed, at)),
        _ => None,
    }
}

/// What a handle with properties stands for.
enum Owner<'a> {
    Key(&'a KeyObject),
    Hash(&'a HashObject),
    Algorithm(Provider),
}

impl<'a> Owner<'a> {
    fn of(h: usize) -> Result<Owner<'a>, i32> {
        if let Some(key) = handle::get::<KeyObject>(h) {
            return Ok(Owner::Key(key));
        }
        if let Some(hash) = handle::get::<HashObject>(h) {
            return Ok(Owner::Hash(hash));
        }
        resolve(h).map(Owner::Algorithm)
    }
}

/// The property of a name.
///
/// # Safety
/// `name` is a NUL-terminated string.
unsafe fn find(name: *const u16) -> Option<Property> {
    PROPERTIES.into_iter().find_map(|(known, property)| {
        let known: Vec<u16> = known.encode_utf16().chain([0]).collect();
        // SAFETY: the caller's string.
        unsafe { is_name(name, &known, exactly) }.then_some(property)
    })
}

/// # Safety
/// `name` is null or a NUL-terminated string, `out` is null or has room for
/// `size` bytes, `needed` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn BCryptGetProperty(h: usize, name: *const u16, out: *mut u8, size: u32, needed: *mut u32, flags: u32) -> i32 {
    let query = || {
        let owner = Owner::of(h)?;
        require(!name.is_null() && !needed.is_null() && flags == 0)?;
        // SAFETY: the caller's string.
        let property = unsafe { find(name) }.ok_or(NOT_SUPPORTED)?;
        let value = match owner {
            Owner::Key(key) => key_value(key, property),
            Owner::Hash(hash) => value(hash.provider_handle, hash.provider, true, property, out as usize),
            Owner::Algorithm(provider) => value(h, provider, false, property, out as usize),
        };
        // SAFETY: the caller's contract.
        unsafe { give(&value.ok_or(NOT_SUPPORTED)?, out, size, needed) }
    };
    code(query())
}

/// The chaining mode of a name. CCM is not here.
///
/// # Safety
/// `value` is a NUL-terminated string.
unsafe fn mode(value: *const u8) -> Result<Mode, i32> {
    /// Two more names that Windows knows.
    const OTHERS: [&str; 2] = ["ChainingModeCCM", "ChainingModeN/A"];
    // SAFETY: the caller's string.
    let is = |name: &[u16]| unsafe { is_name(value.cast(), name, exactly) };
    let is_other = |name: &&str| is(&name.encode_utf16().chain([0]).collect::<Vec<u16>>());
    match Mode::ALL.into_iter().find(|m| is(m.name())) {
        Some(mode) => Ok(mode),
        None if OTHERS.iter().any(is_other) => Err(NOT_SUPPORTED),
        None => Err(INVALID_PARAMETER),
    }
}

/// # Safety
/// `name` is null or a NUL-terminated string, `value` is null or has `size`
/// readable bytes; a name in it is NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn BCryptSetProperty(h: usize, name: *const u16, value: *const u8, size: u32, flags: u32) -> i32 {
    let set = || {
        if is_pseudo(h) {
            return Err(ACCESS_DENIED);
        }
        // SAFETY: the caller's string.
        let property = || if name.is_null() { None } else { unsafe { find(name) } };
        let valid = !value.is_null() && flags == 0;
        if let Some(key) = handle::get::<KeyObject>(h) {
            let Material::Aes(aes) = &mut key.material else { return Err(NOT_SUPPORTED) };
            match property() {
                Some(Property::ChainingMode) => {
                    require(valid)?;
                    // SAFETY: the caller's string.
                    aes.mode = unsafe { mode(value) }?;
                }
                Some(Property::Iv) => {
                    require(valid && size as usize == BLOCK_LEN)?;
                    // SAFETY: the caller's buffer of that size.
                    aes.iv = unsafe { value.cast::<Block>().read() };
                }
                _ => return Err(NOT_SUPPORTED),
            }
            return Ok(());
        }
        if handle::get::<HashObject>(h).is_some() {
            return Err(NOT_SUPPORTED);
        }
        let provider = handle::get::<Provider>(h).ok_or(INVALID_HANDLE)?;
        match (&mut provider.kind, property()) {
            (Kind::Aes(current), Some(Property::ChainingMode)) => {
                require(valid)?;
                // SAFETY: the caller's string.
                *current = unsafe { mode(value) }?;
                Ok(())
            }
            (Kind::Aes(_) | Kind::Rng, _) => Err(NOT_SUPPORTED),
            (Kind::Hash(_) | Kind::Rsa, _) => Err(INVALID_HANDLE),
        }
    };
    code(set())
}
