//! Algorithm handles: `BCryptOpenAlgorithmProvider`, the pseudo-handles of
//! Windows 10, and the lists of algorithms and providers.
//!
//! Measured on Windows: names are exact; another case of a name is
//! STATUS_NOT_SUPPORTED, an unknown one STATUS_NOT_FOUND. Hashes may be
//! opened for HMAC and as reusable, AES with the HMAC flag (which does
//! nothing), RSA and RNG with no flag.

use crate::status::*;
use crate::{code, require};
use opos_crypto::hash::Algorithm;
use opos_rtl::handle::{self, Object};

/// `BCRYPT_ALG_HANDLE_HMAC_FLAG`
const HMAC_FLAG: u32 = 0x8;
/// `BCRYPT_HASH_REUSABLE_FLAG`
pub(crate) const REUSABLE_FLAG: u32 = 0x20;

/// `BCRYPT_CIPHER_INTERFACE`, `BCRYPT_HASH_INTERFACE`,
/// `BCRYPT_ASYMMETRIC_ENCRYPTION_INTERFACE`, `BCRYPT_RNG_INTERFACE`
const CIPHER_INTERFACE: u32 = 1;
const HASH_INTERFACE: u32 = 2;
const ASYMMETRIC_INTERFACE: u32 = 3;
const RNG_INTERFACE: u32 = 6;

/// `BCRYPT_CIPHER_OPERATION`, `BCRYPT_HASH_OPERATION`,
/// `BCRYPT_ASYMMETRIC_ENCRYPTION_OPERATION`, `BCRYPT_RNG_OPERATION`
const CIPHER_OPERATION: u32 = 0x1;
const HASH_OPERATION: u32 = 0x2;
const ASYMMETRIC_OPERATION: u32 = 0x4;
const RNG_OPERATION: u32 = 0x20;
/// Every operation `BCryptEnumAlgorithms` knows.
const ALL_OPERATIONS: u32 = 0x7F;

/// `MS_PRIMITIVE_PROVIDER`
const PROVIDER: &[u16] = &wide::<29>("Microsoft Primitive Provider");

/// A name as a NUL-terminated string.
const fn wide<const N: usize>(name: &str) -> [u16; N] {
    let mut out = [0; N];
    let mut i = 0;
    while i < name.len() {
        out[i] = name.as_bytes()[i] as u16;
        i += 1;
    }
    out
}

/// How the blocks of a cipher hang together.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    Cbc,
    Ecb,
    Cfb,
    Gcm,
}

impl Mode {
    pub(crate) const ALL: [Mode; 4] = [Mode::Cbc, Mode::Ecb, Mode::Cfb, Mode::Gcm];

    /// Its name as the property ChainingMode, with its terminator.
    pub(crate) fn name(self) -> &'static [u16] {
        match self {
            Mode::Cbc => &const { wide::<16>("ChainingModeCBC") },
            Mode::Ecb => &const { wide::<16>("ChainingModeECB") },
            Mode::Cfb => &const { wide::<16>("ChainingModeCFB") },
            Mode::Gcm => &const { wide::<16>("ChainingModeGCM") },
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Hash(Algorithm),
    /// AES, with the chaining mode its keys start with.
    Aes(Mode),
    Rsa,
    Rng,
}

impl Kind {
    const ALL: [Kind; 8] = [
        Kind::Aes(Mode::Cbc),
        Kind::Hash(Algorithm::Sha256),
        Kind::Hash(Algorithm::Sha384),
        Kind::Hash(Algorithm::Sha512),
        Kind::Hash(Algorithm::Sha1),
        Kind::Hash(Algorithm::Md5),
        Kind::Rsa,
        Kind::Rng,
    ];

    /// The algorithm's name with its terminator.
    pub(crate) fn name(self) -> &'static [u16] {
        match self {
            Kind::Hash(Algorithm::Md5) => &const { wide::<4>("MD5") },
            Kind::Hash(Algorithm::Sha1) => &const { wide::<5>("SHA1") },
            Kind::Hash(Algorithm::Sha256) => &const { wide::<7>("SHA256") },
            Kind::Hash(Algorithm::Sha384) => &const { wide::<7>("SHA384") },
            Kind::Hash(Algorithm::Sha512) => &const { wide::<7>("SHA512") },
            Kind::Aes(_) => &const { wide::<4>("AES") },
            Kind::Rsa => &const { wide::<4>("RSA") },
            Kind::Rng => &const { wide::<4>("RNG") },
        }
    }

    pub(crate) fn interface(self) -> u32 {
        match self {
            Kind::Aes(_) => CIPHER_INTERFACE,
            Kind::Hash(_) => HASH_INTERFACE,
            Kind::Rsa => ASYMMETRIC_INTERFACE,
            Kind::Rng => RNG_INTERFACE,
        }
    }

    fn operation(self) -> u32 {
        match self {
            Kind::Aes(_) => CIPHER_OPERATION,
            Kind::Hash(_) => HASH_OPERATION,
            Kind::Rsa => ASYMMETRIC_OPERATION,
            Kind::Rng => RNG_OPERATION,
        }
    }

    /// The flags it can be opened with.
    fn flags(self) -> u32 {
        match self {
            Kind::Hash(_) => HMAC_FLAG | REUSABLE_FLAG,
            Kind::Aes(_) => HMAC_FLAG,
            Kind::Rsa | Kind::Rng => 0,
        }
    }
}

/// An open algorithm.
#[derive(Clone, Copy)]
pub(crate) struct Provider {
    pub(crate) kind: Kind,
    /// Its hashes are HMACs.
    pub(crate) keyed: bool,
    /// Its hashes start again when they are finished.
    pub(crate) reusable: bool,
}

impl Object for Provider {
    const MARK: u32 = u32::from_le_bytes(*b"ALG ");
}

/// Whether `h` is a pseudo-handle, of whatever algorithm.
pub(crate) fn is_pseudo(h: usize) -> bool {
    (1..0x1000).contains(&h)
}

/// What the pseudo-handles stand for (`BCRYPT_SHA256_ALG_HANDLE` ...).
fn pseudo(h: usize) -> Option<Provider> {
    let (kind, keyed) = match h {
        0x21 => (Kind::Hash(Algorithm::Md5), false),
        0x31 => (Kind::Hash(Algorithm::Sha1), false),
        0x41 => (Kind::Hash(Algorithm::Sha256), false),
        0x51 => (Kind::Hash(Algorithm::Sha384), false),
        0x61 => (Kind::Hash(Algorithm::Sha512), false),
        0x81 => (Kind::Rng, false),
        0x91 => (Kind::Hash(Algorithm::Md5), true),
        0xA1 => (Kind::Hash(Algorithm::Sha1), true),
        0xB1 => (Kind::Hash(Algorithm::Sha256), true),
        0xC1 => (Kind::Hash(Algorithm::Sha384), true),
        0xD1 => (Kind::Hash(Algorithm::Sha512), true),
        0xE1 => (Kind::Rsa, false),
        0x1A1 => (Kind::Aes(Mode::Cbc), false),
        0x1B1 => (Kind::Aes(Mode::Ecb), false),
        0x1C1 => (Kind::Aes(Mode::Cfb), false),
        0x1E1 => (Kind::Aes(Mode::Gcm), false),
        _ => return None,
    };
    Some(Provider { kind, keyed, reusable: false })
}

/// The algorithm of a handle. The pseudo-handle of an algorithm that is not
/// here is not supported.
pub(crate) fn resolve(h: usize) -> Result<Provider, i32> {
    if is_pseudo(h) {
        return pseudo(h).ok_or(NOT_SUPPORTED);
    }
    handle::get::<Provider>(h).copied().ok_or(INVALID_HANDLE)
}

/// Whether a program's string is `name` (with its terminator), when
/// `equal` compares characters.
///
/// # Safety
/// `s` is a NUL-terminated string.
pub(crate) unsafe fn is_name(s: *const u16, name: &[u16], equal: fn(u16, u16) -> bool) -> bool {
    // SAFETY: the first difference, at the latest a terminator, ends it.
    name.iter().enumerate().all(|(i, &c)| equal(unsafe { *s.add(i) }, c))
}

pub(crate) fn exactly(a: u16, b: u16) -> bool {
    a == b
}

fn but_for_case(a: u16, b: u16) -> bool {
    let upper = |c: u16| if (0x61..=0x7A).contains(&c) { c - 0x20 } else { c };
    upper(a) == upper(b)
}

/// The algorithm of a name.
///
/// # Safety
/// `name` is a NUL-terminated string.
unsafe fn find(name: *const u16) -> Result<Kind, i32> {
    // SAFETY: the caller's string.
    let named = |equal: fn(u16, u16) -> bool| Kind::ALL.into_iter().find(|k| unsafe { is_name(name, k.name(), equal) });
    named(exactly).ok_or_else(|| if named(but_for_case).is_some() { NOT_SUPPORTED } else { NOT_FOUND })
}

/// # Safety
/// `out` is null or writable; the names are null or NUL-terminated strings.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn BCryptOpenAlgorithmProvider(out: *mut usize, algorithm: *const u16, implementation: *const u16, flags: u32) -> i32 {
    let open = || {
        require(!out.is_null() && !algorithm.is_null() && flags & !(HMAC_FLAG | REUSABLE_FLAG) == 0)?;
        // SAFETY: the caller's string.
        let kind = unsafe { find(algorithm) }?;
        require(flags & !kind.flags() == 0)?;
        // SAFETY: the caller's string.
        if !implementation.is_null() && !unsafe { is_name(implementation, PROVIDER, exactly) } {
            return Err(NOT_FOUND);
        }
        let provider = Provider { kind, keyed: flags & HMAC_FLAG != 0, reusable: flags & REUSABLE_FLAG != 0 };
        // SAFETY: checked above.
        unsafe { *out = handle::open(provider) };
        Ok(())
    };
    code(open())
}

/// A hash or key made with the algorithm may outlive its handle.
#[unsafe(no_mangle)]
pub extern "system" fn BCryptCloseAlgorithmProvider(h: usize, _flags: u32) -> i32 {
    if handle::close::<Provider>(h) { SUCCESS } else { INVALID_HANDLE }
}

// -------------------------------------------------------------- lists ----

/// BCRYPT_ALGORITHM_IDENTIFIER.
#[repr(C)]
pub struct AlgorithmIdentifier {
    pub name: *const u16,
    pub class: u32,
    pub flags: u32,
}

/// Hands out a list that `BCryptFreeBuffer` frees; an empty one is null.
///
/// # Safety
/// `count` and `list` are null or writable.
unsafe fn give<T>(items: impl Iterator<Item = T>, count: *mut u32, list: *mut *mut T) {
    let items: alloc::boxed::Box<[T]> = items.collect();
    // SAFETY: the caller's variables.
    unsafe {
        *count = items.len() as u32;
        *list = if items.is_empty() { core::ptr::null_mut() } else { alloc::boxed::Box::into_raw(items).cast() };
    }
}

/// The algorithms for the operations asked for (0: all).
///
/// # Safety
/// `count` and `list` are null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn BCryptEnumAlgorithms(operations: u32, count: *mut u32, list: *mut *mut AlgorithmIdentifier, flags: u32) -> i32 {
    if count.is_null() || list.is_null() || flags != 0 || operations & !ALL_OPERATIONS != 0 {
        return INVALID_PARAMETER;
    }
    let wanted = Kind::ALL.into_iter().filter(|k| operations == 0 || k.operation() & operations != 0);
    // SAFETY: checked above.
    unsafe { give(wanted.map(|k| AlgorithmIdentifier { name: k.name().as_ptr(), class: k.interface(), flags: 0 }), count, list) };
    SUCCESS
}

/// The one provider of every algorithm there is (a list of
/// BCRYPT_PROVIDER_NAME, a pointer each).
///
/// # Safety
/// `algorithm` is null or a NUL-terminated string, `count` and `list` are
/// null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn BCryptEnumProviders(algorithm: *const u16, count: *mut u32, list: *mut *mut *const u16, flags: u32) -> i32 {
    if algorithm.is_null() || count.is_null() || list.is_null() || flags != 0 {
        return INVALID_PARAMETER;
    }
    // SAFETY: the caller's string and variables.
    unsafe {
        if let Err(e) = find(algorithm) {
            return e;
        }
        give(core::iter::once(PROVIDER.as_ptr()), count, list);
    }
    SUCCESS
}

/// # Safety
/// `p` is null or a list of one of the functions above.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn BCryptFreeBuffer(p: *mut u8) {
    if !p.is_null() {
        // SAFETY: a block of the process heap, which needs no size.
        unsafe { alloc::alloc::dealloc(p, core::alloc::Layout::new::<usize>()) };
    }
}

/// Whether only the algorithms FIPS 140 approves may be used: no.
///
/// # Safety
/// `enabled` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn BCryptGetFipsAlgorithmMode(enabled: *mut u8) -> i32 {
    if enabled.is_null() {
        return INVALID_PARAMETER;
    }
    // SAFETY: the caller's variable.
    unsafe { *enabled = 0 };
    SUCCESS
}
