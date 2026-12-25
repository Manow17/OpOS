//! Cryptographic primitives of OpOS, written from their specifications
//! (nothing taken from another implementation) and tested on the host
//! against the specifications' own test vectors.
//!
//! * [`chacha20`]: the ChaCha20 block function and stream cipher of RFC
//!   8439 (sections 2.1 to 2.4).
//! * [`sha512`]: SHA-512 (FIPS 180-4).
//! * [`md5`], [`sha1`], [`sha256`], [`sha384`]: what Windows programs ask
//!   for (RFC 1321, FIPS 180-4).
//! * [`hash`]: these hash functions chosen at run time, HMAC (RFC 2104) and
//!   PBKDF2 (RFC 8018).
//! * [`aes`], [`gcm`]: AES (FIPS 197) in ECB, CBC, CFB (SP 800-38A) and GCM
//!   (SP 800-38D), constant-time.
//! * [`rc4`]: RC4, for old programs and files only.
//! * [`ed25519`]: Ed25519 signatures (RFC 8032): keys from seeds, signing
//!   and verification, constant-time where secrets are handled.
//! * [`rsa`]: RSA's public half (RFC 8017): checking PKCS #1 v1.5
//!   signatures.
//! * [`der`]: a reader of DER (X.690), what certificates are written in.
//! * [`rng`]: the generator behind the kernel's random numbers: an entropy
//!   pool compressed with the ChaCha20 block function, and a fast-key-erasure
//!   ChaCha20 generator (each refill's first 32 bytes become the next key,
//!   and bytes handed out are wiped from its buffer, so a later look at its
//!   state cannot recover earlier output).
//!
//! No floating point, no allocation, no `unsafe`: the crate runs in the
//! kernel (soft-float) as well as on the host.

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

pub mod aes;
mod blocks;
pub mod chacha20;
pub mod der;
pub mod ed25519;
pub mod gcm;
pub mod hash;
pub mod md5;
pub mod rc4;
pub mod rng;
pub mod rsa;
pub mod sha1;
pub mod sha256;
pub mod sha384;
pub mod sha512;
