//! `opos-pkg`: OpOS's packages, the App Store's repositories and the
//! installer, written from their specifications (PKWARE's APPNOTE for
//! ZIP, RFC 1951 for DEFLATE; nothing taken from another implementation).
//!
//! * [`zip`]: ZIP archives read as hostile input, and written.
//! * [`deflate`]: a small DEFLATE compressor for the archives OpOS's
//!   tools write (the reader is `opos-inflate`'s, shared with the image
//!   decoders).
//! * [`manifest`]: a package's manifest, a repository's catalogue,
//!   versions.
//! * [`sign`]: Ed25519 signatures (`opos-crypto`) of catalogues and
//!   packages, and the keys a system trusts.
//! * [`replay`]: the serial numbers of the catalogues a system has
//!   accepted, so an old one is refused.
//! * [`store`]: repositories over HTTP (`opos-http`) or in folders, and the
//!   checks every downloaded byte passes.
//! * [`install`]: installing, updating and removing apps through a
//!   staging folder, so an interruption never leaves half an app;
//!   registering them with the launcher and where Windows lists installed
//!   programs.
//!
//! The crate does no I/O of its own: `store.exe` and `oppkg.exe` give it
//! files, the registry and sockets; the host tests give it all three in
//! memory. No `unsafe`, no floating point.

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod deflate;
pub mod install;
pub mod manifest;
pub mod replay;
pub mod sign;
pub mod store;
pub mod zip;

use alloc::vec::Vec;
use install::{RegValue, System};
use sign::TrustedKey;

/// The keys `sys` trusts: the registry's (`HKLM\SOFTWARE\OpOS\Store\
/// TrustedKeys`, REG_SZ values of 64 hex digits; others are skipped) and
/// the release key built in.
pub fn trusted_keys(sys: &mut dyn System) -> Vec<TrustedKey> {
    let mut v: Vec<TrustedKey> = sys
        .reg_values(sign::TRUSTED_KEYS)
        .into_iter()
        .filter_map(|(name, value)| match value {
            RegValue::Sz(hex) => sign::parse_key(&hex).map(|public| TrustedKey { name, public }),
            RegValue::Dword(_) => None,
        })
        .collect();
    if let Some(k) = sign::release_key() {
        if !v.iter().any(|t| t.public == k.public) {
            v.push(k);
        }
    }
    v
}

#[cfg(test)]
mod tests;
