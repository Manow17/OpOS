//! SHA-384 as FIPS 180-4 defines it (sections 5.3.4 and 6.5): SHA-512 from
//! another initial value, cut to 48 bytes.

use crate::sha512::Sha512;
pub use crate::sha512::BLOCK_LEN;

/// The digest's length in bytes.
pub const DIGEST_LEN: usize = 48;

/// The initial hash value (section 5.3.4): the first 64 bits of the
/// fractional parts of the square roots of the ninth to sixteenth primes.
const H0: [u64; 8] = [
    0xcbbb9d5dc1059ed8, 0x629a292a367cd507, 0x9159015a3070dd17, 0x152fecd8f70e5939,
    0x67332667ffc00b31, 0x8eb44a8768581511, 0xdb0c2e0d64f98fa7, 0x47b5481dbefa4fa4,
];

/// A SHA-384 computation in progress.
#[derive(Clone)]
pub struct Sha384(Sha512);

impl Default for Sha384 {
    fn default() -> Self {
        Sha384::new()
    }
}

impl Sha384 {
    pub const fn new() -> Sha384 {
        Sha384(Sha512::from_state(H0))
    }

    /// Takes the next bytes of the message.
    pub fn update(&mut self, data: &[u8]) {
        self.0.update(data);
    }

    /// Pads the message and gives its digest.
    pub fn finish(self) -> [u8; DIGEST_LEN] {
        let mut out = [0u8; DIGEST_LEN];
        out.copy_from_slice(&self.0.finish()[..DIGEST_LEN]);
        out
    }
}
