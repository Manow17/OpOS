//! ChaCha20 as RFC 8439 defines it: a 256-bit key, a 96-bit nonce and a
//! 32-bit block counter (section 2.3), the keystream XORed with the data
//! (section 2.4).

/// "expand 32-byte k", the first four words of every state (section 2.3).
pub const CONSTANTS: [u32; 4] = [0x6170_7865, 0x3320_646E, 0x7962_2D32, 0x6B20_6574];

pub const KEY_LEN: usize = 32;
pub const NONCE_LEN: usize = 12;
pub const BLOCK_LEN: usize = 64;

/// The quarter round of section 2.1 on four words.
pub fn quarter_round(mut a: u32, mut b: u32, mut c: u32, mut d: u32) -> (u32, u32, u32, u32) {
    a = a.wrapping_add(b);
    d ^= a;
    d = d.rotate_left(16);
    c = c.wrapping_add(d);
    b ^= c;
    b = b.rotate_left(12);
    a = a.wrapping_add(b);
    d ^= a;
    d = d.rotate_left(8);
    c = c.wrapping_add(d);
    b ^= c;
    b = b.rotate_left(7);
    (a, b, c, d)
}

/// The quarter round on four words of a state (section 2.2).
pub fn quarter_round_state(s: &mut [u32; 16], a: usize, b: usize, c: usize, d: usize) {
    let (x, y, z, w) = quarter_round(s[a], s[b], s[c], s[d]);
    s[a] = x;
    s[b] = y;
    s[c] = z;
    s[d] = w;
}

/// The initial state of section 2.3: constants, key, counter, nonce, each
/// word little-endian.
pub fn initial_state(key: &[u8; KEY_LEN], counter: u32, nonce: &[u8; NONCE_LEN]) -> [u32; 16] {
    let word = |b: &[u8], i: usize| u32::from_le_bytes([b[4 * i], b[4 * i + 1], b[4 * i + 2], b[4 * i + 3]]);
    let mut s = [0u32; 16];
    s[..4].copy_from_slice(&CONSTANTS);
    for i in 0..8 {
        s[4 + i] = word(key, i);
    }
    s[12] = counter;
    for i in 0..3 {
        s[13 + i] = word(nonce, i);
    }
    s
}

/// Twenty rounds (ten column and diagonal pairs) and the addition of the
/// initial state: the block function's result as words.
pub fn block_words(initial: &[u32; 16]) -> [u32; 16] {
    let mut s = *initial;
    for _ in 0..10 {
        quarter_round_state(&mut s, 0, 4, 8, 12);
        quarter_round_state(&mut s, 1, 5, 9, 13);
        quarter_round_state(&mut s, 2, 6, 10, 14);
        quarter_round_state(&mut s, 3, 7, 11, 15);
        quarter_round_state(&mut s, 0, 5, 10, 15);
        quarter_round_state(&mut s, 1, 6, 11, 12);
        quarter_round_state(&mut s, 2, 7, 8, 13);
        quarter_round_state(&mut s, 3, 4, 9, 14);
    }
    for (w, i) in s.iter_mut().zip(initial) {
        *w = w.wrapping_add(*i);
    }
    s
}

/// The ChaCha20 block function (section 2.3): 64 bytes of keystream.
pub fn block(key: &[u8; KEY_LEN], counter: u32, nonce: &[u8; NONCE_LEN]) -> [u8; BLOCK_LEN] {
    let words = block_words(&initial_state(key, counter, nonce));
    let mut out = [0u8; BLOCK_LEN];
    for (chunk, w) in out.chunks_exact_mut(4).zip(words) {
        chunk.copy_from_slice(&w.to_le_bytes());
    }
    out
}

/// The block counter would pass 2^32 - 1: RFC 8439 limits one key and
/// nonce to 2^32 blocks (256 GiB).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CounterOverflow;

/// ChaCha20 encryption and decryption (section 2.4): XORs `data` with the
/// keystream that starts at block `counter`. The data must end within the
/// counter's range; nothing is changed otherwise.
pub fn xor_keystream(key: &[u8; KEY_LEN], counter: u32, nonce: &[u8; NONCE_LEN], data: &mut [u8]) -> Result<(), CounterOverflow> {
    let blocks = data.len().div_ceil(BLOCK_LEN) as u64;
    if u64::from(counter) + blocks > 1 << 32 {
        return Err(CounterOverflow);
    }
    for (j, chunk) in data.chunks_mut(BLOCK_LEN).enumerate() {
        let ks = block(key, counter.wrapping_add(j as u32), nonce);
        for (d, k) in chunk.iter_mut().zip(ks) {
            *d ^= k;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(s: &str) -> Vec<u8> {
        let digits: Vec<u8> = s.bytes().filter(u8::is_ascii_hexdigit).collect();
        digits.chunks(2).map(|p| u8::from_str_radix(core::str::from_utf8(p).unwrap(), 16).unwrap()).collect()
    }

    fn key_of(s: &str) -> [u8; 32] {
        hex(s).try_into().unwrap()
    }

    fn nonce_of(s: &str) -> [u8; 12] {
        hex(s).try_into().unwrap()
    }

    /// 00:01:02:...:1f, the key of sections 2.3.2 and 2.4.2.
    fn counting_key() -> [u8; 32] {
        core::array::from_fn(|i| i as u8)
    }

    #[test]
    fn quarter_round_of_section_2_1_1() {
        assert_eq!(quarter_round(0x1111_1111, 0x0102_0304, 0x9B8D_6F43, 0x0123_4567), (0xEA2A_92F4, 0xCB1C_F8CE, 0x4581_472E, 0x5881_C4BB));
    }

    #[test]
    fn quarter_round_on_a_state_of_section_2_2_1() {
        let mut s = [
            0x8795_31E0, 0xC5EC_F37D, 0x5164_61B1, 0xC9A6_2F8A, 0x44C2_0EF3, 0x3390_AF7F, 0xD9FC_690B, 0x2A5F_714C, 0x5337_2767, 0xB00A_5631,
            0x974C_541A, 0x359E_9963, 0x5C97_1061, 0x3D63_1689, 0x2098_D9D6, 0x91DB_D320,
        ];
        quarter_round_state(&mut s, 2, 7, 8, 13);
        assert_eq!(
            s,
            [
                0x8795_31E0, 0xC5EC_F37D, 0xBDB8_86DC, 0xC9A6_2F8A, 0x44C2_0EF3, 0x3390_AF7F, 0xD9FC_690B, 0xCFAC_AFD2, 0xE46B_EA80, 0xB00A_5631,
                0x974C_541A, 0x359E_9963, 0x5C97_1061, 0xCCC0_7C79, 0x2098_D9D6, 0x91DB_D320,
            ]
        );
    }

    #[test]
    fn block_function_of_section_2_3_2() {
        let nonce = nonce_of("000000090000004a00000000");
        let s = initial_state(&counting_key(), 1, &nonce);
        assert_eq!(&s[..4], &CONSTANTS);
        assert_eq!(s[4], 0x0302_0100);
        assert_eq!(s[12], 1);
        assert_eq!(&s[13..], &[0x0900_0000, 0x4A00_0000, 0]);
        let out = block(&counting_key(), 1, &nonce);
        assert_eq!(
            out.to_vec(),
            hex("10 f1 e7 e4 d1 3b 59 15 50 0f dd 1f a3 20 71 c4 c7 d1 f4 c7 33 c0 68 03 04 22 aa 9a c3 d4 6c 4e
                 d2 82 64 46 07 9f aa 09 14 c2 d7 05 d9 8b 02 a2 b5 12 9c d1 de 16 4e b9 cb d0 83 e8 a2 50 3c 4e")
        );
    }

    #[test]
    fn encryption_of_section_2_4_2() {
        let nonce = nonce_of("000000000000004a00000000");
        let plain = b"Ladies and Gentlemen of the class of '99: If I could offer you only one tip for the future, sunscreen would be it.";
        let mut data = plain.to_vec();
        xor_keystream(&counting_key(), 1, &nonce, &mut data).unwrap();
        assert_eq!(
            data,
            hex("6e 2e 35 9a 25 68 f9 80 41 ba 07 28 dd 0d 69 81 e9 7e 7a ec 1d 43 60 c2 0a 27 af cc fd 9f ae 0b
                 f9 1b 65 c5 52 47 33 ab 8f 59 3d ab cd 62 b3 57 16 39 d6 24 e6 51 52 ab 8f 53 0c 35 9f 08 61 d8
                 07 ca 0d bf 50 0d 6a 61 56 a3 8e 08 8a 22 b6 5e 52 bc 51 4d 16 cc f8 06 81 8c e9 1a b7 79 37 36
                 5a f9 0b bf 74 a3 5b e6 b4 0b 8e ed f2 78 5e 42 87 4d")
        );
        // Decryption is the same operation.
        xor_keystream(&counting_key(), 1, &nonce, &mut data).unwrap();
        assert_eq!(data, plain.to_vec());
    }

    #[test]
    fn block_test_vectors_of_appendix_a_1() {
        let zero = [0u8; 32];
        let no_nonce = [0u8; 12];
        // #1: all zero, counter 0.
        assert_eq!(
            block(&zero, 0, &no_nonce).to_vec(),
            hex("76 b8 e0 ad a0 f1 3d 90 40 5d 6a e5 53 86 bd 28 bd d2 19 b8 a0 8d ed 1a a8 36 ef cc 8b 77 0d c7
                 da 41 59 7c 51 57 48 8d 77 24 e0 3f b8 d8 4a 37 6a 43 b8 f4 15 18 a1 1c c3 87 b6 69 b2 ee 65 86")
        );
        // #2: all zero, counter 1.
        assert_eq!(
            block(&zero, 1, &no_nonce).to_vec(),
            hex("9f 07 e7 be 55 51 38 7a 98 ba 97 7c 73 2d 08 0d cb 0f 29 a0 48 e3 65 69 12 c6 53 3e 32 ee 7a ed
                 29 b7 21 76 9c e6 4e 43 d5 71 33 b0 74 d8 39 d5 31 ed 1f 28 51 0a fb 45 ac e1 0a 1f 4b 79 4d 6f")
        );
        // #3: key ending in 01, counter 1.
        let mut key = [0u8; 32];
        key[31] = 1;
        assert_eq!(
            block(&key, 1, &no_nonce).to_vec(),
            hex("3a eb 52 24 ec f8 49 92 9b 9d 82 8d b1 ce d4 dd 83 20 25 e8 01 8b 81 60 b8 22 84 f3 c9 49 aa 5a
                 8e ca 00 bb b4 a7 3b da d1 92 b5 c4 2f 73 f2 fd 4e 27 36 44 c8 b3 61 25 a6 4a dd eb 00 6c 13 a0")
        );
        // #4: key starting with 00 ff, counter 2.
        let mut key = [0u8; 32];
        key[1] = 0xFF;
        assert_eq!(
            block(&key, 2, &no_nonce).to_vec(),
            hex("72 d5 4d fb f1 2e c4 4b 36 26 92 df 94 13 7f 32 8f ea 8d a7 39 90 26 5e c1 bb be a1 ae 9a f0 ca
                 13 b2 5a a2 6c b4 a6 48 cb 9b 9d 1b e6 5b 2c 09 24 a6 6c 54 d5 45 ec 1b 73 74 f4 87 2e 99 f0 96")
        );
        // #5: zero key, nonce ending in 02, counter 0.
        let mut nonce = [0u8; 12];
        nonce[11] = 2;
        assert_eq!(
            block(&zero, 0, &nonce).to_vec(),
            hex("c2 c6 4d 37 8c d5 36 37 4a e2 04 b9 ef 93 3f cd 1a 8b 22 88 b3 df a4 96 72 ab 76 5b 54 ee 27 c7
                 8a 97 0e 0e 95 5c 14 f3 a8 8e 74 1b 97 c2 86 f7 5f 8f c2 99 e8 14 83 62 fa 19 8a 39 53 1b ed 6d")
        );
    }

    #[test]
    fn encryption_test_vector_of_appendix_a_2_3() {
        let key = key_of("1c 92 40 a5 eb 55 d3 8a f3 33 88 86 04 f6 b5 f0 47 39 17 c1 40 2b 80 09 9d ca 5c bc 20 70 75 c0");
        let mut nonce = [0u8; 12];
        nonce[11] = 2;
        let plain = b"'Twas brillig, and the slithy toves\nDid gyre and gimble in the wabe:\nAll mimsy were the borogoves,\nAnd the mome raths outgrabe.";
        let mut data = plain.to_vec();
        xor_keystream(&key, 42, &nonce, &mut data).unwrap();
        assert_eq!(
            data,
            hex("62 e6 34 7f 95 ed 87 a4 5f fa e7 42 6f 27 a1 df 5f b6 91 10 04 4c 0d 73 11 8e ff a9 5b 01 e5 cf
                 16 6d 3d f2 d7 21 ca f9 b2 1e 5f b1 4c 61 68 71 fd 84 c5 4f 9d 65 b2 83 19 6c 7f e4 f6 05 53 eb
                 f3 9c 64 02 c4 22 34 e3 2a 35 6b 3e 76 43 12 a6 1a 55 32 05 57 16 ea d6 96 25 68 f8 7d 3f 3f 77
                 04 c6 a8 d1 bc d1 bf 4d 50 d6 15 4b 6d a7 31 b1 87 b5 8d fd 72 8a fa 36 75 7a 79 7a c1 88 d1")
        );
    }

    #[test]
    fn keystream_is_the_same_however_the_data_is_cut() {
        let key = counting_key();
        let nonce = nonce_of("000000000000004a00000000");
        let mut whole = vec![0u8; 1000];
        xor_keystream(&key, 7, &nonce, &mut whole).unwrap();
        for (j, chunk) in whole.chunks(BLOCK_LEN).enumerate() {
            assert_eq!(chunk, &block(&key, 7 + j as u32, &nonce)[..chunk.len()]);
        }
    }

    #[test]
    fn the_counter_may_not_wrap() {
        let key = counting_key();
        let nonce = [0u8; 12];
        let mut one = [0u8; 64];
        assert_eq!(xor_keystream(&key, u32::MAX, &nonce, &mut one), Ok(()));
        let mut two = [0u8; 65];
        assert_eq!(xor_keystream(&key, u32::MAX, &nonce, &mut two), Err(CounterOverflow));
        assert_eq!(two, [0u8; 65], "data changed although the call failed");
        let mut nothing = [0u8; 0];
        assert_eq!(xor_keystream(&key, u32::MAX, &nonce, &mut nothing), Ok(()));
    }
}
