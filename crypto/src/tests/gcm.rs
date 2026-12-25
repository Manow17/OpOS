//! GCM against the test cases of its original description (McGrew and
//! Viega), and against changes of anything.

use super::*;
use crate::sha512::tests::hex;

const NONCE: &str = "cafebabefacedbaddecaf888";
const ASSOCIATED: &str = "feedfacedeadbeeffeedfacedeadbeefabaddad2";
const TEXT: &str = "d9313225f88406e5a55909c5aff5269a86a7a9531534f7da2e4c303d8a318a72\
                    1c3c0c95956809532fcf0e2449a6b525b16aedf5aa0de657ba637b39";

#[track_caller]
fn check(key: &str, nonce: &str, associated: &str, plain: &str, encrypted: &str, tag: &str) {
    let aes = Aes::new(&hex(key)).unwrap();
    let nonce = hex(nonce);
    let mut data = hex(plain);
    assert_eq!(encrypt(&aes, &nonce, &hex(associated), &mut data), *hex(tag));
    assert_eq!(data, hex(encrypted));
    assert!(decrypt(&aes, &nonce, &hex(associated), &mut data, &hex(tag)));
    assert_eq!(data, hex(plain));
}

/// Test cases 1, 2, 4, 5, 6 and 16.
#[test]
fn test_cases() {
    let (zeros, no_nonce) = ("0".repeat(32), "0".repeat(24));
    check(&zeros, &no_nonce, "", "", "", "58e2fccefa7e3061367f1d57a4e7455a");
    check(&zeros, &no_nonce, "", &zeros, "0388dace60b6a392f328c2b971b2fe78", "ab6e47d42cec13bdf53a67b21257bddf");
    let key = "feffe9928665731c6d6a8f9467308308";
    let encrypted = "42831ec2217774244b7221b784d0d49ce3aa212f2c02a4e035c17e2329aca12e\
                     21d514b25466931c7d8f6a5aac84aa051ba30b396a0aac973d58e091";
    check(key, NONCE, ASSOCIATED, TEXT, encrypted, "5bc94fbc3221a5db94fae95ae7121a47");
    let encrypted = "61353b4c2806934a777ff51fa22a4755699b2a714fcdc6f83766e5f97b6c7423\
                     73806900e49f24b22b097544d4896b424989b5e1ebac0f07c23f4598";
    check(key, &NONCE[..16], ASSOCIATED, TEXT, encrypted, "3612d2e79e3b0785561be14aaca2fccb");
    let long = "9313225df88406e555909c5aff5269aa6a7a9538534f7da1e4c303d2a318a728\
                c3c0c95156809539fcf0e2429a6b525416aedbf5a0de6a57a637b39b";
    let encrypted = "8ce24998625615b603a033aca13fb894be9112a5c3a211a8ba262a3cca7e2ca7\
                     01e4a9a4fba43c90ccdcb281d48c7c6fd62875d2aca417034c34aee5";
    check(key, long, ASSOCIATED, TEXT, encrypted, "619cc5aefffe0bfa462af43c1699d050");
    let encrypted = "522dc1f099567d07f47f37a32a84427d643a8cdcbfe5c0c97598a2bd2555d1aa\
                     8cb08e48590dbb3da7b08b1056828838c5f61e6393ba7a0abcc9f662";
    check(&key.repeat(2), NONCE, ASSOCIATED, TEXT, encrypted, "76fc6ece0f4e1768cddf8853bb2d551b");
}

/// Whatever is changed, nothing is decrypted.
#[test]
fn changes_are_refused() {
    let aes = Aes::new(&[3; 16]).unwrap();
    let nonce = [5; 12];
    let mut encrypted = *b"a message of more than one block";
    let tag = encrypt(&aes, &nonce, b"with it", &mut encrypted);
    let refused = |nonce: &[u8], associated: &[u8], data: &[u8], tag: &[u8]| {
        let mut copy = data.to_vec();
        assert!(!decrypt(&aes, nonce, associated, &mut copy, tag));
        assert_eq!(copy, data);
    };
    for i in 0..8 * TAG_LEN {
        let mut wrong = tag;
        wrong[i / 8] ^= 1 << (i % 8);
        refused(&nonce, b"with it", &encrypted, &wrong);
    }
    for i in 0..encrypted.len() {
        let mut wrong = encrypted;
        wrong[i] ^= 1;
        refused(&nonce, b"with it", &wrong, &tag);
    }
    refused(&nonce, b"with It", &encrypted, &tag);
    refused(&nonce, b"with it\0", &encrypted, &tag);
    refused(&nonce, b"with it", &encrypted[..31], &tag);
    refused(&[6; 12], b"with it", &encrypted, &tag);
    // A tag may be cut, but not to anything.
    for length in 0..MIN_TAG_LEN {
        refused(&nonce, b"with it", &encrypted, &tag[..length]);
    }
    for length in MIN_TAG_LEN..=TAG_LEN {
        assert!(decrypt(&aes, &nonce, b"with it", &mut encrypted.clone(), &tag[..length]));
    }
}
