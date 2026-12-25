//! SHA-512 as FIPS 180-4 defines it (sections 4.1.3, 4.2.3, 5.1.2, 5.3.5
//! and 6.4), for Ed25519 and the store's package digests.
//!
//! [`Sha512`] takes its message in pieces of any length ([`Sha512::update`])
//! and gives the 64-byte digest at the end ([`Sha512::finish`]);
//! [`sha512`] does both for a message held whole. Messages up to 2^64 - 1
//! bytes (the length field holds 2^128 - 1 bits; the count kept here is of
//! bytes in a `u64`, more than any message OpOS hashes). No branch or
//! memory index depends on the message's bytes.

/// The digest's length in bytes.
pub const DIGEST_LEN: usize = 64;
/// The block's length in bytes.
pub const BLOCK_LEN: usize = 128;

/// The first 64 bits of the fractional parts of the cube roots of the
/// first eighty primes (FIPS 180-4 section 4.2.3).
const K: [u64; 80] = [
    0x428a2f98d728ae22, 0x7137449123ef65cd, 0xb5c0fbcfec4d3b2f, 0xe9b5dba58189dbbc,
    0x3956c25bf348b538, 0x59f111f1b605d019, 0x923f82a4af194f9b, 0xab1c5ed5da6d8118,
    0xd807aa98a3030242, 0x12835b0145706fbe, 0x243185be4ee4b28c, 0x550c7dc3d5ffb4e2,
    0x72be5d74f27b896f, 0x80deb1fe3b1696b1, 0x9bdc06a725c71235, 0xc19bf174cf692694,
    0xe49b69c19ef14ad2, 0xefbe4786384f25e3, 0x0fc19dc68b8cd5b5, 0x240ca1cc77ac9c65,
    0x2de92c6f592b0275, 0x4a7484aa6ea6e483, 0x5cb0a9dcbd41fbd4, 0x76f988da831153b5,
    0x983e5152ee66dfab, 0xa831c66d2db43210, 0xb00327c898fb213f, 0xbf597fc7beef0ee4,
    0xc6e00bf33da88fc2, 0xd5a79147930aa725, 0x06ca6351e003826f, 0x142929670a0e6e70,
    0x27b70a8546d22ffc, 0x2e1b21385c26c926, 0x4d2c6dfc5ac42aed, 0x53380d139d95b3df,
    0x650a73548baf63de, 0x766a0abb3c77b2a8, 0x81c2c92e47edaee6, 0x92722c851482353b,
    0xa2bfe8a14cf10364, 0xa81a664bbc423001, 0xc24b8b70d0f89791, 0xc76c51a30654be30,
    0xd192e819d6ef5218, 0xd69906245565a910, 0xf40e35855771202a, 0x106aa07032bbd1b8,
    0x19a4c116b8d2d0c8, 0x1e376c085141ab53, 0x2748774cdf8eeb99, 0x34b0bcb5e19b48a8,
    0x391c0cb3c5c95a63, 0x4ed8aa4ae3418acb, 0x5b9cca4f7763e373, 0x682e6ff3d6b2b8a3,
    0x748f82ee5defb2fc, 0x78a5636f43172f60, 0x84c87814a1f0ab72, 0x8cc702081a6439ec,
    0x90befffa23631e28, 0xa4506cebde82bde9, 0xbef9a3f7b2c67915, 0xc67178f2e372532b,
    0xca273eceea26619c, 0xd186b8c721c0c207, 0xeada7dd6cde0eb1e, 0xf57d4f7fee6ed178,
    0x06f067aa72176fba, 0x0a637dc5a2c898a6, 0x113f9804bef90dae, 0x1b710b35131c471b,
    0x28db77f523047d84, 0x32caab7b40c72493, 0x3c9ebe0a15c9bebc, 0x431d67c49c100d4c,
    0x4cc5d4becb3e42b6, 0x597f299cfc657e2a, 0x5fcb6fab3ad6faec, 0x6c44198c4a475817,
];

/// The initial hash value (section 5.3.5): the first 64 bits of the
/// fractional parts of the square roots of the first eight primes.
const H0: [u64; 8] = [
    0x6a09e667f3bcc908,
    0xbb67ae8584caa73b,
    0x3c6ef372fe94f82b,
    0xa54ff53a5f1d36f1,
    0x510e527fade682d1,
    0x9b05688c2b3e6c1f,
    0x1f83d9abfb41bd6b,
    0x5be0cd19137e2179,
];

/// A SHA-512 computation in progress.
#[derive(Clone)]
pub struct Sha512 {
    h: [u64; 8],
    /// Bytes of an unfinished block.
    buf: [u8; BLOCK_LEN],
    used: usize,
    /// Bytes taken in all.
    len: u64,
}

impl Default for Sha512 {
    fn default() -> Self {
        Sha512::new()
    }
}

impl Sha512 {
    pub const fn new() -> Sha512 {
        Sha512::from_state(H0)
    }

    /// From another initial hash value, for the functions that are SHA-512
    /// but for it (SHA-384).
    pub(crate) const fn from_state(h: [u64; 8]) -> Sha512 {
        Sha512 { h, buf: [0; BLOCK_LEN], used: 0, len: 0 }
    }

    /// Takes the next bytes of the message.
    pub fn update(&mut self, mut data: &[u8]) {
        self.len = self.len.wrapping_add(data.len() as u64);
        if self.used > 0 {
            let take = (BLOCK_LEN - self.used).min(data.len());
            self.buf[self.used..self.used + take].copy_from_slice(&data[..take]);
            self.used += take;
            data = &data[take..];
            if self.used < BLOCK_LEN {
                return;
            }
            let block = self.buf;
            compress(&mut self.h, &block);
            self.used = 0;
        }
        let mut blocks = data.chunks_exact(BLOCK_LEN);
        for b in &mut blocks {
            compress(&mut self.h, b.try_into().unwrap());
        }
        let rest = blocks.remainder();
        self.buf[..rest.len()].copy_from_slice(rest);
        self.used = rest.len();
    }

    /// Pads the message (section 5.1.2) and gives its digest.
    pub fn finish(mut self) -> [u8; DIGEST_LEN] {
        let bits = u128::from(self.len) << 3;
        let mut pad = [0u8; 2 * BLOCK_LEN];
        pad[0] = 0x80;
        // One 1 bit, zeros to 112 bytes past a block's start, then the
        // 128-bit length.
        let zeros = (BLOCK_LEN + 112 - 1 - self.used) % BLOCK_LEN;
        let n = 1 + zeros;
        pad[n..n + 16].copy_from_slice(&bits.to_be_bytes());
        self.update(&pad[..n + 16]);
        debug_assert_eq!(self.used, 0);
        let mut out = [0u8; DIGEST_LEN];
        for (o, h) in out.chunks_exact_mut(8).zip(self.h) {
            o.copy_from_slice(&h.to_be_bytes());
        }
        // Nothing of the message is left behind in the state.
        self.buf = [0; BLOCK_LEN];
        core::hint::black_box(&self.buf);
        out
    }
}

/// The digest of `data`.
pub fn sha512(data: &[u8]) -> [u8; DIGEST_LEN] {
    let mut s = Sha512::new();
    s.update(data);
    s.finish()
}

/// The digest of the concatenation of `parts`.
pub fn sha512_parts(parts: &[&[u8]]) -> [u8; DIGEST_LEN] {
    let mut s = Sha512::new();
    for p in parts {
        s.update(p);
    }
    s.finish()
}

/// The compression function on one block (section 6.4.2).
fn compress(h: &mut [u64; 8], block: &[u8; BLOCK_LEN]) {
    let mut w = [0u64; 80];
    for (t, c) in block.chunks_exact(8).enumerate() {
        w[t] = u64::from_be_bytes(c.try_into().unwrap());
    }
    for t in 16..80 {
        let s0 = w[t - 15].rotate_right(1) ^ w[t - 15].rotate_right(8) ^ (w[t - 15] >> 7);
        let s1 = w[t - 2].rotate_right(19) ^ w[t - 2].rotate_right(61) ^ (w[t - 2] >> 6);
        w[t] = s1.wrapping_add(w[t - 7]).wrapping_add(s0).wrapping_add(w[t - 16]);
    }
    let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = *h;
    for t in 0..80 {
        let big_s1 = e.rotate_right(14) ^ e.rotate_right(18) ^ e.rotate_right(41);
        let ch = (e & f) ^ (!e & g);
        let t1 = hh.wrapping_add(big_s1).wrapping_add(ch).wrapping_add(K[t]).wrapping_add(w[t]);
        let big_s0 = a.rotate_right(28) ^ a.rotate_right(34) ^ a.rotate_right(39);
        let maj = (a & b) ^ (a & c) ^ (b & c);
        let t2 = big_s0.wrapping_add(maj);
        hh = g;
        g = f;
        f = e;
        e = d.wrapping_add(t1);
        d = c;
        c = b;
        b = a;
        a = t1.wrapping_add(t2);
    }
    for (x, v) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
        *x = x.wrapping_add(v);
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn hex(s: &str) -> Vec<u8> {
        let s: Vec<u8> = s.bytes().filter(|b| b.is_ascii_hexdigit()).collect();
        s.chunks(2).map(|p| u8::from_str_radix(core::str::from_utf8(p).unwrap(), 16).unwrap()).collect()
    }

    /// FIPS 180-4's examples (NIST's "SHA-512" example document: one
    /// block, two blocks) and the empty message.
    #[test]
    fn nist_examples() {
        assert_eq!(
            sha512(b"abc").to_vec(),
            hex("ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f")
        );
        assert_eq!(
            sha512(b"abcdefghbcdefghicdefghijdefghijkefghijklfghijklmghijklmnhijklmnoijklmnopjklmnopqklmnopqrlmnopqrsmnopqrstnopqrstu").to_vec(),
            hex("8e959b75dae313da8cf4f72814fc143f8f7779c6eb9f7fa17299aeadb6889018501d289e4900f7e4331b99dec4b5433ac7d329eeb6dd26545e96e55b874be909")
        );
        assert_eq!(
            sha512(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq").to_vec(),
            hex("204a8fc6dda82f0a0ced7beb8e08a41657c16ef468b228a8279be331a703c33596fd15c13b1b07f9aa1d3bea57789ca031ad85c7a71dd70354ec631238ca3445")
        );
        assert_eq!(
            sha512(b"").to_vec(),
            hex("cf83e1357eefb8bdf1542850d66d8007d620e4050b5715dc83f4a921d36ce9ce47d0d13c5d85f2b0ff8318d2877eec2f63b931bd47417a81a538327af927da3e")
        );
    }

    /// NIST's long example: a million 'a's.
    #[test]
    fn a_million_a() {
        let mut s = Sha512::new();
        let chunk = [b'a'; 1000];
        for _ in 0..1000 {
            s.update(&chunk);
        }
        assert_eq!(
            s.finish().to_vec(),
            hex("e718483d0ce769644e2e42c7bc15b4638e1f98b13b2044285632a803afa973ebde0ff244877ea60a4cb0432ce577c31beb009c5c2c49aa2e4eadb217ad8cc09b")
        );
    }

    /// Every length around the padding's edges (111, 112, 127, 128 bytes
    /// and so on) gives the same digest however the message is cut.
    #[test]
    fn pieces_and_lengths() {
        let data: Vec<u8> = (0..700u32).map(|i| (i * 31 + 7) as u8).collect();
        for n in 0..data.len() {
            let whole = sha512(&data[..n]);
            for cut in [0, 1, 63, 111, 112, 127, 128, 129, 255, 256] {
                if cut > n {
                    continue;
                }
                let mut s = Sha512::new();
                s.update(&data[..cut]);
                s.update(&data[cut..n]);
                assert_eq!(s.finish(), whole, "{n} bytes cut at {cut}");
            }
            let mut s = Sha512::new();
            for b in &data[..n] {
                s.update(core::slice::from_ref(b));
            }
            assert_eq!(s.finish(), whole, "{n} bytes one at a time");
        }
    }

    /// Lengths a byte either side of the padding's edges, against digests
    /// Windows's own SHA-512 gave for the same bytes (PowerShell's
    /// `[Security.Cryptography.SHA512]::Create().ComputeHash`, the .NET
    /// Framework's managed SHA-512)
    /// (`(i * 31 + 7) mod 256` for i from 0).
    #[test]
    fn windows_digests() {
        let data: Vec<u8> = (0..700u32).map(|i| (i * 31 + 7) as u8).collect();
        for (n, want) in WINDOWS {
            assert_eq!(sha512(&data[..*n]).to_vec(), hex(want), "{n} bytes");
        }
    }

    const WINDOWS: &[(usize, &str)] = &include!("tests/sha512_windows.txt");
}
