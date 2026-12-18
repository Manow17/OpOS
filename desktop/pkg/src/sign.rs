//! Signatures of catalogues and packages, and the keys a system trusts.
//!
//! A signature is a small text file beside what it signs (`catalog.sig`,
//! `<package>.zip.sig`):
//!
//! ```text
//! opos-signature 1
//! key <the signer's Ed25519 public key, 64 hex digits>
//! signature <the Ed25519 signature, 128 hex digits>
//! ```
//!
//! What is signed is not the file itself but a message naming what kind
//! of file it is and holding its SHA-512: `"OpOS signed file 1\0"`, the
//! kind (`catalogue` or `package`), `"\0"`, the 64-byte digest. So a
//! catalogue's signature can never pass for a package's, and a file of
//! any size is checked with one small Ed25519 verification after one pass
//! of SHA-512.
//!
//! A signature counts only when its key is one the system trusts:
//!
//! * the keys under `HKLM\SOFTWARE\OpOS\Store\TrustedKeys` (each value a
//!   key: its name is what the key is called, its data the public key in
//!   hex, REG_SZ). Test images add the test key there
//!   ([`TEST_PUBLIC_KEY`]); no image ships with it;
//! * the release key built in from `desktop/pkg/keys/release.pub`
//!   ([`release_key`]), when that file holds one. The repository holds
//!   no release key yet: its owner makes the key pair offline (`cargo
//!   xtask store-key new`) and commits only the public half.

use crate::manifest::hex;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use opos_crypto::ed25519;
use opos_crypto::sha512::sha512;

/// The registry key holding the trusted keys (under HKLM).
pub const TRUSTED_KEYS: &str = "SOFTWARE\\OpOS\\Store\\TrustedKeys";

/// The test key's public half: the key OpOS's tests sign their
/// repositories with. Its private half (`desktop/pkg/keys/
/// TEST-KEY-NOT-SECRET.seed`) is in the repository for anyone to read,
/// so only test images, which add it to the registry for their run, may
/// trust it.
pub const TEST_PUBLIC_KEY: &str = include_str!("../keys/test.pub");

/// The name test images give the test key in the registry.
pub const TEST_KEY_NAME: &str = "OpOS-test-key-not-secret";

/// What a signature covers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Catalogue,
    Package,
}

impl Kind {
    fn tag(self) -> &'static [u8] {
        match self {
            Kind::Catalogue => b"catalogue",
            Kind::Package => b"package",
        }
    }
}

/// A trusted key: its name and public half.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrustedKey {
    pub name: String,
    pub public: [u8; 32],
}

/// Why a signature was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SignError {
    /// The signature file is not one.
    Malformed,
    /// Signed by a key the system does not trust (its first 8 bytes in
    /// hex).
    Untrusted(String),
    /// The signature does not match the bytes.
    Mismatch,
}

impl core::fmt::Display for SignError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            SignError::Malformed => f.write_str("its signature file is damaged"),
            SignError::Untrusted(k) => write!(f, "it is signed by a key this system does not trust ({k}...)"),
            SignError::Mismatch => f.write_str("its signature does not match its contents (it was changed after it was signed)"),
        }
    }
}

/// The message a signature signs.
fn message(kind: Kind, data: &[u8]) -> Vec<u8> {
    let mut m = Vec::with_capacity(96);
    m.extend_from_slice(b"OpOS signed file 1\0");
    m.extend_from_slice(kind.tag());
    m.push(0);
    m.extend_from_slice(&sha512(data));
    m
}

/// 32 bytes from 64 hex digits (white space around them ignored).
pub fn parse_key(s: &str) -> Option<[u8; 32]> {
    let s = s.trim();
    if s.len() != 64 {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, o) in out.iter_mut().enumerate() {
        *o = u8::from_str_radix(s.get(i * 2..i * 2 + 2)?, 16).ok()?;
    }
    Some(out)
}

/// The key in a key file: its first line that is not empty and not a
/// `#` comment.
pub fn key_in_file(text: &str) -> Option<[u8; 32]> {
    text.lines().map(str::trim).find(|l| !l.is_empty() && !l.starts_with('#')).and_then(parse_key)
}

/// The release key built in (`desktop/pkg/keys/release.pub`), if that
/// file holds one.
pub fn release_key() -> Option<TrustedKey> {
    key_in_file(include_str!("../keys/release.pub")).map(|public| TrustedKey { name: "OpOS release".into(), public })
}

/// The signature file for `data`, signed with the key of `seed`.
pub fn sign(seed: &[u8; 32], kind: Kind, data: &[u8]) -> String {
    let kp = ed25519::Keypair::from_seed(seed);
    let sig = kp.sign(&message(kind, data));
    format!("opos-signature 1\nkey {}\nsignature {}\n", hex(&kp.public()), hex(&sig))
}

/// Checks `sig_file` against `data`: which trusted key signed it.
pub fn verify<'k>(sig_file: &[u8], kind: Kind, data: &[u8], trusted: &'k [TrustedKey]) -> Result<&'k TrustedKey, SignError> {
    if sig_file.len() > 1024 {
        return Err(SignError::Malformed);
    }
    let text = core::str::from_utf8(sig_file).map_err(|_| SignError::Malformed)?;
    let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
    if lines.next() != Some("opos-signature 1") {
        return Err(SignError::Malformed);
    }
    let key = lines.next().and_then(|l| l.strip_prefix("key ")).and_then(parse_key).ok_or(SignError::Malformed)?;
    let sig_hex = lines.next().and_then(|l| l.strip_prefix("signature ")).ok_or(SignError::Malformed)?.trim();
    if lines.next().is_some() || sig_hex.len() != 128 {
        return Err(SignError::Malformed);
    }
    let mut sig = [0u8; 64];
    for (i, o) in sig.iter_mut().enumerate() {
        // `get`: a character of several bytes can straddle a pair.
        let pair = sig_hex.get(i * 2..i * 2 + 2).ok_or(SignError::Malformed)?;
        *o = u8::from_str_radix(pair, 16).map_err(|_| SignError::Malformed)?;
    }
    let t = trusted.iter().find(|t| t.public == key).ok_or_else(|| SignError::Untrusted(hex(&key[..8])))?;
    if !ed25519::verify(&key, &message(kind, data), &sig) {
        return Err(SignError::Mismatch);
    }
    Ok(t)
}
