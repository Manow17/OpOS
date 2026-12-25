//! AES against the examples of its specifications.

use super::*;
use crate::sha512::tests::hex;

fn block(text: &str) -> Block {
    hex(text).try_into().unwrap()
}

fn blocks(text: &str) -> Vec<Block> {
    hex(text).as_chunks().0.to_vec()
}

/// The key and the four blocks of SP 800-38A, appendix F.
const KEY: &str = "2b7e151628aed2a6abf7158809cf4f3c";
const TEXT: &str = "6bc1bee22e409f96e93d7e117393172aae2d8a571e03ac9c9eb76fac45af8e51\
                    30c81c46a35ce411e5fbc1191a0a52eff69f2445df4f9b17ad2b417be66c3710";
const IV: &str = "000102030405060708090a0b0c0d0e0f";

/// FIPS 197, appendix C.
#[test]
fn fips_197() {
    let key: Vec<u8> = (0..32).collect();
    for (length, encrypted) in [
        (16, "69c4e0d86a7b0430d8cdb78070b4c55a"),
        (24, "dda97ca4864cdfe06eaf70a0ec0d7191"),
        (32, "8ea2b7ca516745bfeafc49904b496089"),
    ] {
        let aes = Aes::new(&key[..length]).unwrap();
        let plain = block("00112233445566778899aabbccddeeff");
        let mut data = [plain];
        aes.encrypt(&mut data);
        assert_eq!(data[0], block(encrypted));
        aes.decrypt(&mut data);
        assert_eq!(data[0], plain);
    }
}

#[test]
fn key_lengths() {
    for length in (0..64).filter(|n| ![16, 24, 32].contains(n)) {
        assert!(Aes::new(&[0; 64][..length]).is_none());
    }
}

/// SP 800-38A, F.1.1 and F.1.2.
#[test]
fn ecb() {
    let aes = Aes::new(&hex(KEY)).unwrap();
    let encrypted = "3ad77bb40d7a3660a89ecaf32466ef97f5d3d58503b9699de785895a96fdbaaf\
                     43b1cd7f598ece23881b00e3ed0306887b0c785e27e8ad3f8223207104725dd4";
    let mut data = blocks(TEXT);
    aes.encrypt(&mut data);
    assert_eq!(data, blocks(encrypted));
    aes.decrypt(&mut data);
    assert_eq!(data, blocks(TEXT));
}

/// SP 800-38A, F.2.1 and F.2.2, whole and in two parts.
#[test]
fn cbc() {
    let aes = Aes::new(&hex(KEY)).unwrap();
    let encrypted = "7649abac8119b246cee98e9b12e9197d5086cb9b507219ee95db113a917678b2\
                     73bed6b8e3c1743b7116e69e222295163ff1caa1681fac09120eca307586e1a7";
    for cut in 0..=4 {
        let mut data = blocks(TEXT);
        let mut iv = block(IV);
        aes.encrypt_cbc(&mut iv, &mut data[..cut]);
        aes.encrypt_cbc(&mut iv, &mut data[cut..]);
        assert_eq!(data, blocks(encrypted));
        let mut iv = block(IV);
        aes.decrypt_cbc(&mut iv, &mut data[..cut]);
        aes.decrypt_cbc(&mut iv, &mut data[cut..]);
        assert_eq!(data, blocks(TEXT));
    }
}

/// SP 800-38A, F.3.7 and F.3.8.
#[test]
fn cfb8() {
    let aes = Aes::new(&hex(KEY)).unwrap();
    let mut data = hex(TEXT)[..18].to_vec();
    aes.encrypt_cfb8(&mut block(IV), &mut data);
    assert_eq!(data, hex("3b79424c9c0dd436bace9e0ed4586a4f32b9"));
    aes.decrypt_cfb8(&mut block(IV), &mut data);
    assert_eq!(data, hex(TEXT)[..18]);
}

/// More blocks than are worked on together, in every number: each as by
/// itself.
#[test]
fn numbers_of_blocks() {
    let aes = Aes::new(&[7; 32]).unwrap();
    let plain: Vec<Block> = (0..11).map(|i| [i * 23; BLOCK_LEN]).collect();
    for count in 0..plain.len() {
        let mut together = plain[..count].to_vec();
        aes.encrypt(&mut together);
        for (one, block) in together.iter().zip(&plain) {
            assert_eq!(*one, aes.encrypted(*block));
        }
        aes.decrypt(&mut together);
        assert_eq!(together, plain[..count]);
    }
}

/// The S-box in both directions, for each byte.
#[test]
fn substitution() {
    let mut seen = [false; 256];
    for byte in 0..=255u8 {
        let mut lanes = [[byte; BLOCK_LEN]; LANES];
        from_planes(&sub_bytes(to_planes(&lanes)), &mut lanes);
        let value = lanes[0][0];
        assert_eq!(lanes, [[value; BLOCK_LEN]; LANES]);
        assert!(!core::mem::replace(&mut seen[usize::from(value)], true));
        from_planes(&inverse_sub_bytes(to_planes(&lanes)), &mut lanes);
        assert_eq!(lanes, [[byte; BLOCK_LEN]; LANES]);
    }
    assert_eq!(substitute([0x00, 0x01, 0x53, 0xFF]), [0x63, 0x7C, 0xED, 0x16]);
}

#[test]
fn paddings() {
    assert_eq!([0, 1, 15, 16, 17].map(padding), [16, 15, 1, 16, 15]);
    let mut data = [9; 32];
    for count in 1..=16u8 {
        data[32 - usize::from(count)..].fill(count);
        assert_eq!(unpadded(&data), Some(32 - usize::from(count)));
        if count > 1 {
            data[32 - usize::from(count)] ^= 0x80;
            assert_eq!(unpadded(&data), None);
        }
        data.fill(9);
    }
    for wrong in [0, 17, 255] {
        assert_eq!(unpadded(&[wrong; 16]), None);
    }
    assert_eq!(unpadded(&[1; 15]), None);
    assert_eq!(unpadded(&[]), None);
}
