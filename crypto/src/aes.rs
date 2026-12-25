//! AES (FIPS 197) and its modes of operation (NIST SP 800-38A): ECB, CBC
//! and CFB with 8-bit segments. GCM is in [`crate::gcm`].
//!
//! No table is looked up with a secret: four blocks at a time are worked on
//! as eight bit planes, plane `b` holding bit `b` of the 64 bytes. The
//! S-box is computed: a byte's inverse in GF(2^8) is found in the field
//! GF(16)[y] / (y^2 + y + 8), GF(16) being GF(2)[x] / (x^4 + x + 1), where
//! it takes a few multiplications of half bytes. The matrices of bits below
//! change between the two forms of a byte.

/// The bytes of a block.
pub const BLOCK_LEN: usize = 16;

pub type Block = [u8; BLOCK_LEN];

/// How many blocks are worked on together.
const LANES: usize = 4;

/// 64 bytes as bit planes.
type Planes = [u64; 8];

/// Half bytes as bit planes.
type Half = [u64; 4];

// --------------------------------------------------------------- planes ----

/// Turns the eight bytes of a word, seen as a square of bits, on their
/// diagonal.
fn transpose(mut w: u64) -> u64 {
    for (shift, mask) in [(7, 0x00AA_00AA_00AA_00AA), (14, 0x0000_CCCC_0000_CCCC), (28, 0x0000_0000_F0F0_F0F0)] {
        let swap = (w ^ w >> shift) & mask;
        w ^= swap ^ swap << shift;
    }
    w
}

fn to_planes(blocks: &[Block]) -> Planes {
    let mut planes = [0; 8];
    for (i, bytes) in blocks.as_flattened().chunks_exact(8).enumerate() {
        let bits = transpose(bytes.iter().rev().fold(0, |w, &b| w << 8 | u64::from(b)));
        for (plane, of_eight) in planes.iter_mut().zip(bits.to_le_bytes()) {
            *plane |= u64::from(of_eight) << (8 * i);
        }
    }
    planes
}

fn from_planes(planes: &Planes, blocks: &mut [Block]) {
    for (i, bytes) in blocks.as_flattened_mut().chunks_exact_mut(8).enumerate() {
        let bits = planes.iter().rev().fold(0, |w, plane| w << 8 | (plane >> (8 * i) & 0xFF));
        bytes.copy_from_slice(&transpose(bits).to_le_bytes());
    }
}

fn xor<const N: usize>(a: [u64; N], b: [u64; N]) -> [u64; N] {
    core::array::from_fn(|i| a[i] ^ b[i])
}

// ---------------------------------------------------------------- S-box ----

/// A matrix of bits: row `i` says which planes make up plane `i`.
type Matrix = [u8; 8];

/// From AES's form of a byte to the other one, and back with the S-box's
/// affine map (but for its constant).
const FORWARD_IN: Matrix = [0x09, 0x38, 0x7A, 0xC8, 0xA2, 0x0C, 0xD2, 0xA0];
const FORWARD_OUT: Matrix = [0xCF, 0x43, 0x7D, 0x2F, 0x69, 0x76, 0x70, 0xCE];
/// For the inverse S-box: the affine map undone, and just back.
const INVERSE_IN: Matrix = [0x81, 0xFB, 0x9B, 0x5E, 0x8F, 0xB7, 0x78, 0xC6];
const INVERSE_OUT: Matrix = [0xC5, 0x90, 0xE4, 0xC4, 0x1C, 0xDA, 0x96, 0x5A];
/// The constant of the affine map, 0x63.
const CONSTANT: Planes = [!0, !0, 0, 0, 0, !0, !0, 0];

#[inline(always)]
fn apply(matrix: &Matrix, x: Planes) -> Planes {
    core::array::from_fn(|i| (0..8).filter(|j| matrix[i] >> j & 1 != 0).fold(0, |sum, j| sum ^ x[j]))
}

/// A product in GF(16).
fn multiply(a: Half, b: Half) -> Half {
    let sum = |k: usize| (0..4).filter(|&i| k.wrapping_sub(i) < 4).fold(0, |s, i| s ^ a[i] & b[k - i]);
    // x^4 = x + 1
    let high = [sum(4), sum(5), sum(6)];
    [sum(0) ^ high[0], sum(1) ^ high[0] ^ high[1], sum(2) ^ high[1] ^ high[2], sum(3) ^ high[2]]
}

/// The inverse in GF(16), of 0 it is 0: each bit as a sum of products.
fn invert([a, b, c, d]: Half) -> Half {
    let (ab, ac, ad, bc, bd, cd) = (a & b, a & c, a & d, b & c, b & d, c & d);
    let bcd = bc & d;
    [
        a ^ b ^ c ^ d ^ ac ^ bc ^ (ab & c) ^ bcd,
        d ^ ab ^ ac ^ bc ^ bd ^ (ab & d),
        c ^ d ^ ab ^ ac ^ ad ^ (ac & d),
        b ^ c ^ d ^ ad ^ bd ^ cd ^ bcd,
    ]
}

/// The inverse of each byte in the other form: that of `h y + l` is
/// `(h y + h + l) / (8 h^2 + h l + l^2)`.
fn invert_bytes([l0, l1, l2, l3, h0, h1, h2, h3]: Planes) -> Planes {
    let (low, high) = ([l0, l1, l2, l3], [h0, h1, h2, h3]);
    let eight_squares = [h2, h1 ^ h2 ^ h3, h1, h0 ^ h2 ^ h3];
    let squares = [l0 ^ l2, l2, l1 ^ l3, l3];
    let divisor = invert(xor(xor(eight_squares, squares), multiply(high, low)));
    let ([a, b, c, d], [e, f, g, h]) = (multiply(xor(high, low), divisor), multiply(high, divisor));
    [a, b, c, d, e, f, g, h]
}

fn sub_bytes(state: Planes) -> Planes {
    xor(apply(&FORWARD_OUT, invert_bytes(apply(&FORWARD_IN, state))), CONSTANT)
}

fn inverse_sub_bytes(state: Planes) -> Planes {
    apply(&INVERSE_OUT, invert_bytes(apply(&INVERSE_IN, xor(state, CONSTANT))))
}

// ----------------------------------------------------- rows and columns ----

/// The bits of row 0 in a plane; a block's bytes go down the columns.
const ROW: u64 = 0x1111_1111_1111_1111;

/// Moves row `r` by `r` columns (backwards by `4 - r`, which undoes it).
fn shift_rows(state: Planes, back: bool) -> Planes {
    state.map(|plane| {
        (1..4).fold(plane & ROW, |out, r| {
            let row = plane & ROW << r;
            let by = 4 * if back { 4 - r } else { r };
            // Each block's 16 bits are turned by themselves.
            let low = 0x0001_0001_0001_0001 * ((1u64 << (16 - by)) - 1);
            out | (row >> by & low) | (row << (16 - by) & !low)
        })
    })
}

/// Every byte replaced by the one `n` rows below it.
fn below<const N: u32>(state: Planes) -> Planes {
    let stays = ROW * ((1 << (4 - N)) - 1);
    state.map(|plane| (plane >> N & stays) | (plane << (4 - N) & !stays))
}

/// Every byte times x in GF(2^8).
fn double([a, b, c, d, e, f, g, h]: Planes) -> Planes {
    [h, a ^ h, b, c ^ h, d ^ h, e, f, g]
}

fn mix_columns(state: Planes) -> Planes {
    let next = below::<1>(state);
    let pairs = xor(state, next);
    xor(xor(double(pairs), next), below::<2>(pairs))
}

/// The inverse matrix is the matrix itself times one with 5 and 4.
fn inverse_mix_columns(state: Planes) -> Planes {
    let pairs = xor(state, below::<2>(state));
    mix_columns(xor(state, double(double(pairs))))
}

// --------------------------------------------------------------- cipher ----

/// A key made ready.
#[derive(Clone)]
pub struct Aes {
    keys: [Planes; 15],
    rounds: usize,
}

impl Aes {
    /// With a key of 16, 24 or 32 bytes.
    pub fn new(key: &[u8]) -> Option<Aes> {
        if !matches!(key.len(), 16 | 24 | 32) {
            return None;
        }
        let words = key.len() / 4;
        let rounds = words + 6;
        let mut schedule = [[0u8; 4]; 60];
        schedule.as_flattened_mut()[..key.len()].copy_from_slice(key);
        let mut constant = 1u8;
        for i in words..4 * (rounds + 1) {
            let mut word = schedule[i - 1];
            if i % words == 0 {
                word.rotate_left(1);
                word = substitute(word);
                word[0] ^= constant;
                constant = constant << 1 ^ (constant >> 7) * 0x1B;
            } else if words > 6 && i % words == 4 {
                word = substitute(word);
            }
            schedule[i] = core::array::from_fn(|j| word[j] ^ schedule[i - words][j]);
        }
        let mut keys = [[0; 8]; 15];
        for (planes, key) in keys.iter_mut().zip(schedule.as_flattened().as_chunks::<BLOCK_LEN>().0) {
            *planes = to_planes(&[*key; LANES]);
        }
        Some(Aes { keys, rounds })
    }

    fn encrypt_planes(&self, state: Planes) -> Planes {
        let last = self.rounds;
        let mut state = xor(state, self.keys[0]);
        for key in &self.keys[1..last] {
            state = xor(mix_columns(shift_rows(sub_bytes(state), false)), *key);
        }
        xor(shift_rows(sub_bytes(state), false), self.keys[last])
    }

    fn decrypt_planes(&self, state: Planes) -> Planes {
        let last = self.rounds;
        let mut state = inverse_sub_bytes(shift_rows(xor(state, self.keys[last]), true));
        for key in self.keys[1..last].iter().rev() {
            state = inverse_sub_bytes(shift_rows(inverse_mix_columns(xor(state, *key)), true));
        }
        xor(state, self.keys[0])
    }

    /// Runs every block through a cipher, four at a time.
    fn each(blocks: &mut [Block], cipher: impl Fn(Planes) -> Planes) {
        for some in blocks.chunks_mut(LANES) {
            let mut lanes = [[0; BLOCK_LEN]; LANES];
            lanes[..some.len()].copy_from_slice(some);
            from_planes(&cipher(to_planes(&lanes)), &mut lanes);
            some.copy_from_slice(&lanes[..some.len()]);
        }
    }

    /// Encrypts blocks, each by itself (ECB).
    pub fn encrypt(&self, blocks: &mut [Block]) {
        Aes::each(blocks, |state| self.encrypt_planes(state));
    }

    /// Decrypts blocks, each by itself (ECB).
    pub fn decrypt(&self, blocks: &mut [Block]) {
        Aes::each(blocks, |state| self.decrypt_planes(state));
    }

    fn encrypted(&self, block: Block) -> Block {
        let mut one = [block];
        self.encrypt(&mut one);
        one[0]
    }

    /// Encrypts blocks in CBC mode; `iv` becomes the one for what follows.
    pub fn encrypt_cbc(&self, iv: &mut Block, blocks: &mut [Block]) {
        for block in blocks {
            *iv = self.encrypted(xor_blocks(iv, block));
            *block = *iv;
        }
    }

    /// Decrypts blocks in CBC mode; `iv` becomes the one for what follows.
    pub fn decrypt_cbc(&self, iv: &mut Block, blocks: &mut [Block]) {
        for some in blocks.chunks_mut(LANES) {
            let mut before = [[0; BLOCK_LEN]; LANES];
            before[..some.len()].copy_from_slice(some);
            self.decrypt(some);
            for (block, encrypted) in some.iter_mut().zip(before) {
                *block = xor_blocks(block, iv);
                *iv = encrypted;
            }
        }
    }

    /// Encrypts bytes in CFB mode with 8-bit segments; `iv` becomes the one
    /// for what follows.
    pub fn encrypt_cfb8(&self, iv: &mut Block, data: &mut [u8]) {
        for byte in data {
            *byte ^= self.encrypted(*iv)[0];
            shift_in(iv, *byte);
        }
    }

    /// Decrypts bytes in CFB mode with 8-bit segments; `iv` becomes the one
    /// for what follows.
    pub fn decrypt_cfb8(&self, iv: &mut Block, data: &mut [u8]) {
        for byte in data {
            let encrypted = *byte;
            *byte ^= self.encrypted(*iv)[0];
            shift_in(iv, encrypted);
        }
    }

    /// Adds the key stream of a counter in the last four bytes of a block
    /// (GCM's CTR mode); the counter goes on for what follows.
    pub(crate) fn apply_counter(&self, counter: &mut Block, data: &mut [u8]) {
        for some in data.chunks_mut(LANES * BLOCK_LEN) {
            let mut stream = [[0; BLOCK_LEN]; LANES];
            for block in &mut stream[..some.len().div_ceil(BLOCK_LEN)] {
                *block = *counter;
                let number = u32::from_be_bytes([counter[12], counter[13], counter[14], counter[15]]);
                counter[12..].copy_from_slice(&number.wrapping_add(1).to_be_bytes());
            }
            self.encrypt(&mut stream);
            some.iter_mut().zip(stream.as_flattened()).for_each(|(b, s)| *b ^= s);
        }
    }
}

/// The S-box for each byte of a word of the key schedule.
fn substitute(word: [u8; 4]) -> [u8; 4] {
    let mut lanes = [[0; BLOCK_LEN]; LANES];
    lanes[0][..4].copy_from_slice(&word);
    from_planes(&sub_bytes(to_planes(&lanes)), &mut lanes);
    core::array::from_fn(|i| lanes[0][i])
}

pub(crate) fn xor_blocks(a: &Block, b: &Block) -> Block {
    core::array::from_fn(|i| a[i] ^ b[i])
}

fn shift_in(iv: &mut Block, byte: u8) {
    iv.rotate_left(1);
    iv[BLOCK_LEN - 1] = byte;
}

// -------------------------------------------------------------- padding ----

/// How many bytes PKCS #7 adds to `length` bytes; each has that value.
pub fn padding(length: usize) -> usize {
    BLOCK_LEN - length % BLOCK_LEN
}

/// The length without the padding of the last block, if that is right. How
/// long it takes does not tell what is wrong.
pub fn unpadded(data: &[u8]) -> Option<usize> {
    let block = data.last_chunk::<BLOCK_LEN>()?;
    let count = block[BLOCK_LEN - 1];
    let mut wrong = u8::from(count == 0) | u8::from(usize::from(count) > BLOCK_LEN);
    for (i, &byte) in block.iter().rev().enumerate() {
        wrong |= u8::from(i < usize::from(count)) * (byte ^ count);
    }
    (wrong == 0).then(|| data.len() - usize::from(count))
}

#[cfg(test)]
#[path = "tests/aes.rs"]
mod tests;
