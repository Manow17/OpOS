//! Contexts of providers. Key containers hold nothing here: a program may
//! make one (and then uses the context for hashes, random numbers and keys
//! it brings), but it is not there the next time, and RSA keys to be kept in
//! it cannot be made.

use super::*;
use crate::text::{astr, wstr};
use alloc::vec;
use alloc::vec::Vec;
use opos_rtl::handle::{self, Object};

const ERROR_NO_MORE_ITEMS: u32 = 259;

const PROV_RSA_FULL: u32 = 1;
const PROV_RSA_AES: u32 = 24;
/// The types there can be.
const TYPES: core::ops::RangeInclusive<u32> = 1..=999;

/// CryptAcquireContext's flags.
const CRYPT_VERIFYCONTEXT: u32 = 0xF000_0000;
const CRYPT_NEWKEYSET: u32 = 0x08;
const CRYPT_DELETEKEYSET: u32 = 0x10;
const CRYPT_MACHINE_KEYSET: u32 = 0x20;
const CRYPT_SILENT: u32 = 0x40;
const CRYPT_DEFAULT_CONTAINER_OPTIONAL: u32 = 0x80;
const FLAGS: u32 = CRYPT_VERIFYCONTEXT | CRYPT_NEWKEYSET | CRYPT_DELETEKEYSET | CRYPT_MACHINE_KEYSET | CRYPT_SILENT | CRYPT_DEFAULT_CONTAINER_OPTIONAL;

/// A provider: its name, its type and the RC4 keys it makes (in bits).
struct Provider {
    name: &'static str,
    kind: u32,
    rc4: (u32, u32),
}

/// In the order in which they are listed.
static PROVIDERS: [Provider; 4] = [
    Provider { name: "Microsoft Base Cryptographic Provider v1.0", kind: PROV_RSA_FULL, rc4: (40, 56) },
    Provider { name: "Microsoft Enhanced Cryptographic Provider v1.0", kind: PROV_RSA_FULL, rc4: (128, 128) },
    Provider { name: "Microsoft Enhanced RSA and AES Cryptographic Provider", kind: PROV_RSA_AES, rc4: (128, 128) },
    Provider { name: "Microsoft Strong Cryptographic Provider", kind: PROV_RSA_FULL, rc4: (128, 128) },
];
/// The default ones of the two types.
const STRONG: usize = 3;
const AES: usize = 2;

/// An open context.
pub struct Context {
    provider: &'static Provider,
    container: Vec<u8>,
    /// How often it has to be released.
    uses: u32,
    /// How far the lists of algorithms have been read.
    next: usize,
}

impl Object for Context {
    const MARK: u32 = u32::from_le_bytes(*b"PROV");
}

impl Context {
    pub fn get<'a>(context: usize) -> Result<&'a mut Context, u32> {
        handle::get(context).ok_or(ERROR_INVALID_PARAMETER)
    }

    /// Whether AES and SHA-2 are among its algorithms.
    pub fn has_aes(&self) -> bool {
        self.provider.kind == PROV_RSA_AES
    }

    /// The length in bits of an RC4 key: the default one, and the longest.
    pub fn rc4_bits(&self) -> (u32, u32) {
        self.provider.rc4
    }
}

// ------------------------------------------------------------- contexts ----

fn acquire(container: Option<Vec<u16>>, name: Option<Vec<u16>>, kind: u32, flags: u32) -> Result<Context, u32> {
    require(TYPES.contains(&kind), nte::BAD_PROV_TYPE)?;
    let provider = match name {
        Some(name) => {
            let found = PROVIDERS.iter().find(|p| p.name.encode_utf16().eq(name.iter().copied())).ok_or(nte::KEYSET_NOT_DEF)?;
            require(found.kind == kind, nte::PROV_TYPE_NO_MATCH)?;
            found
        }
        None => match kind {
            PROV_RSA_FULL => &PROVIDERS[STRONG],
            PROV_RSA_AES => &PROVIDERS[AES],
            _ => return Err(nte::PROV_TYPE_NOT_DEF),
        },
    };
    let without_keys = flags & CRYPT_VERIFYCONTEXT != 0;
    let container = container.unwrap_or_default();
    require(flags & !FLAGS == 0 && !(without_keys && !container.is_empty()), nte::BAD_FLAGS)?;
    // No container is kept, so there is none to open or to delete.
    require(without_keys || flags & CRYPT_NEWKEYSET != 0, nte::BAD_KEYSET)?;
    let container = crate::text::w2a(&container);
    Ok(Context { provider, container, uses: 1, next: 0 })
}

/// # Safety
/// `out` is null or writable, the strings are null or NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptAcquireContextW(out: *mut usize, container: *const u16, provider: *const u16, kind: u32, flags: u32) -> i32 {
    // SAFETY: the caller's strings.
    let text = |s: *const u16| (!s.is_null()).then(|| unsafe { wstr(s) }.to_vec());
    // SAFETY: the caller's variable.
    unsafe { open(out, || acquire(text(container), text(provider), kind, flags)) }
}

/// # Safety
/// As for `CryptAcquireContextW`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptAcquireContextA(out: *mut usize, container: *const u8, provider: *const u8, kind: u32, flags: u32) -> i32 {
    // SAFETY: the caller's strings.
    let text = |s: *const u8| (!s.is_null()).then(|| unsafe { astr(s) });
    // SAFETY: the caller's variable.
    unsafe { open(out, || acquire(text(container), text(provider), kind, flags)) }
}

/// # Safety
/// `out` is null or writable.
unsafe fn open(out: *mut usize, acquire: impl FnOnce() -> Result<Context, u32>) -> i32 {
    if out.is_null() {
        return fail(ERROR_INVALID_PARAMETER);
    }
    match acquire() {
        Ok(context) => {
            // SAFETY: the caller's variable.
            unsafe { *out = handle::open(context) };
            fail(0);
            1
        }
        Err(error) => fail(error),
    }
}

/// Hashes and keys of the context stay usable.
#[unsafe(no_mangle)]
pub extern "system" fn CryptReleaseContext(context: usize, flags: u32) -> i32 {
    let release = || {
        let open = Context::get(context)?;
        open.uses -= 1;
        if open.uses == 0 {
            handle::close::<Context>(context);
        }
        // The context is gone also if the flags are wrong.
        require(flags == 0, nte::BAD_FLAGS)
    };
    done(release())
}

#[unsafe(no_mangle)]
pub extern "system" fn CryptContextAddRef(context: usize, _reserved: *const u32, _flags: u32) -> i32 {
    done(Context::get(context).map(|c| c.uses += 1))
}

/// Random bytes from the kernel's generator, which needs none from the
/// program.
///
/// # Safety
/// `out` is null or has `size` writable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptGenRandom(context: usize, size: u32, out: *mut u8) -> i32 {
    let fill = || {
        Context::get(context)?;
        require(!out.is_null(), ERROR_INVALID_PARAMETER)?;
        // SAFETY: the caller's buffer.
        opos_dllrt::gen_random(unsafe { core::slice::from_raw_parts_mut(out, size as usize) }).map_err(|_| nte::FAIL)
    };
    done(fill())
}

// ----------------------------------------------------------------- lists ----

/// # Safety
/// `kind` and `size` are null or writable, `out` is null or has `*size`
/// bytes.
unsafe fn enumerate(index: u32, reserved: *const u32, flags: u32, kind: *mut u32, out: *mut u8, size: *mut u32, convert: fn(&str) -> Vec<u8>) -> Result<(), u32> {
    require(reserved.is_null() && !kind.is_null() && !size.is_null(), ERROR_INVALID_PARAMETER)?;
    require(flags == 0, nte::BAD_FLAGS)?;
    let provider = PROVIDERS.get(index as usize).ok_or(ERROR_NO_MORE_ITEMS)?;
    // SAFETY: the caller's contract.
    unsafe {
        *kind = provider.kind;
        give(&convert(provider.name), out, size)
    }
}

/// The text with a NUL, in bytes.
fn wide(text: &str) -> Vec<u8> {
    text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()
}

fn narrow(text: &str) -> Vec<u8> {
    text.bytes().chain([0]).collect()
}

/// # Safety
/// `kind` and `size` are null or writable, `out` is null or has `*size`
/// bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptEnumProvidersW(index: u32, reserved: *const u32, flags: u32, kind: *mut u32, out: *mut u8, size: *mut u32) -> i32 {
    // SAFETY: the caller's contract.
    done(unsafe { enumerate(index, reserved, flags, kind, out, size, wide) })
}

/// # Safety
/// As for `CryptEnumProvidersW`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptEnumProvidersA(index: u32, reserved: *const u32, flags: u32, kind: *mut u32, out: *mut u8, size: *mut u32) -> i32 {
    // SAFETY: the caller's contract.
    done(unsafe { enumerate(index, reserved, flags, kind, out, size, narrow) })
}

/// An algorithm in a provider's list: ALG_ID, bits (default, least, most),
/// names, and whether only the provider with AES has it.
struct Listed {
    id: u32,
    bits: [u32; 3],
    name: &'static str,
    long_name: &'static str,
    needs_aes: bool,
}

static ALGORITHMS: [Listed; 10] = [
    Listed { id: alg::RC4, bits: [128, 40, 128], name: "RC4", long_name: "RSA Data Security's RC4", needs_aes: false },
    Listed { id: alg::SHA1, bits: [160; 3], name: "SHA-1", long_name: "Secure Hash Algorithm (SHA-1)", needs_aes: false },
    Listed { id: alg::SHA_256, bits: [256; 3], name: "SHA-256", long_name: "Secure Hash Algorithm 256 (SHA-256)", needs_aes: true },
    Listed { id: alg::SHA_384, bits: [384; 3], name: "SHA-384", long_name: "Secure Hash Algorithm 384 (SHA-384)", needs_aes: true },
    Listed { id: alg::SHA_512, bits: [512; 3], name: "SHA-512", long_name: "Secure Hash Algorithm 512 (SHA-512)", needs_aes: true },
    Listed { id: alg::MD5, bits: [128; 3], name: "MD5", long_name: "Message Digest 5 (MD5)", needs_aes: false },
    Listed { id: alg::HMAC, bits: [0; 3], name: "HMAC", long_name: "Hugo's MAC (HMAC)", needs_aes: false },
    Listed { id: alg::AES_128, bits: [128; 3], name: "AES 128", long_name: "Advanced Encryption Standard 128-bit", needs_aes: true },
    Listed { id: alg::AES_192, bits: [192; 3], name: "AES 192", long_name: "Advanced Encryption Standard 192-bit", needs_aes: true },
    Listed { id: alg::AES_256, bits: [256; 3], name: "AES 256", long_name: "Advanced Encryption Standard 256-bit", needs_aes: true },
];

impl Listed {
    /// A length and a name in a field of `room` bytes.
    fn name(name: &str, room: usize) -> Vec<u8> {
        let mut out = (name.len() as u32 + 1).to_le_bytes().to_vec();
        out.extend_from_slice(name.as_bytes());
        out.resize(4 + room, 0);
        out
    }

    /// PROV_ENUMALGS, or PROV_ENUMALGS_EX.
    fn structure(&self, extended: bool) -> Vec<u8> {
        let numbers: &[u32] = if extended { &[self.id, self.bits[0], self.bits[1], self.bits[2], 0] } else { &[self.id, self.bits[0]] };
        let mut out: Vec<u8> = numbers.iter().flat_map(|n| n.to_le_bytes()).collect();
        out.extend(Listed::name(self.name, 20));
        if extended {
            out.extend(Listed::name(self.long_name, 40));
        }
        out
    }
}

/// # Safety
/// `size` is null or writable, `out` is null or has `*size` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptGetProvParam(context: usize, which: u32, out: *mut u8, size: *mut u32, flags: u32) -> i32 {
    const PP_ENUMALGS: u32 = 1;
    const PP_ENUMCONTAINERS: u32 = 2;
    const PP_IMPTYPE: u32 = 3;
    const PP_NAME: u32 = 4;
    const PP_VERSION: u32 = 5;
    const PP_CONTAINER: u32 = 6;
    const PP_PROVTYPE: u32 = 16;
    const PP_ENUMALGS_EX: u32 = 22;
    const PP_UNIQUE_CONTAINER: u32 = 36;
    const CRYPT_FIRST: u32 = 1;
    /// CRYPT_IMPL_SOFTWARE, version 2.0
    const SOFTWARE: u32 = 2;
    const VERSION: u32 = 0x200;
    let param = || {
        let context = Context::get(context)?;
        require(!size.is_null(), ERROR_INVALID_PARAMETER)?;
        let is_list = matches!(which, PP_ENUMALGS | PP_ENUMALGS_EX | PP_ENUMCONTAINERS);
        let number = |n: u32| n.to_le_bytes().to_vec();
        let value = match which {
            PP_ENUMALGS | PP_ENUMALGS_EX => {
                if flags & CRYPT_FIRST != 0 {
                    context.next = 0;
                }
                let has_aes = context.has_aes();
                let listed = ALGORITHMS.iter().filter(|a| has_aes || !a.needs_aes).nth(context.next).ok_or(ERROR_NO_MORE_ITEMS)?;
                listed.structure(which == PP_ENUMALGS_EX)
            }
            PP_ENUMCONTAINERS => return Err(ERROR_NO_MORE_ITEMS),
            _ if flags != 0 => return Err(nte::BAD_FLAGS),
            PP_IMPTYPE => number(SOFTWARE),
            PP_NAME => narrow(context.provider.name),
            PP_VERSION => number(VERSION),
            PP_PROVTYPE => number(context.provider.kind),
            PP_CONTAINER | PP_UNIQUE_CONTAINER if !context.container.is_empty() => context.container.iter().copied().chain([0]).collect(),
            PP_UNIQUE_CONTAINER => vec![0],
            _ => return Err(nte::BAD_TYPE),
        };
        // SAFETY: the caller's contract.
        unsafe { give(&value, out, size) }?;
        if is_list && !out.is_null() {
            context.next += 1;
        }
        Ok(())
    };
    done(param())
}

/// Nothing of a provider can be set.
#[unsafe(no_mangle)]
pub extern "system" fn CryptSetProvParam(context: usize, _which: u32, _data: *const u8, _flags: u32) -> i32 {
    done(Context::get(context).and(Err(nte::BAD_TYPE)))
}
