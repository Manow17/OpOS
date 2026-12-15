//! Cryptographic primitives of OpOS, written from their specifications
//! (nothing taken from another implementation) and tested on the host
//! against the specifications' own test vectors.
//!
//! * [`chacha20`]: the ChaCha20 block function and stream cipher of RFC
//!   8439 (sections 2.1 to 2.4).
//! * [`sha512`]: SHA-512 (FIPS 180-4).
//! * [`ed25519`]: Ed25519 signatures (RFC 8032): keys from seeds, signing
//!   and verification, constant-time where secrets are handled.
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

pub mod chacha20;
pub mod ed25519;
pub mod rng;
pub mod sha512;
