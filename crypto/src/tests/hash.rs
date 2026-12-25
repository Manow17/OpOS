//! The hash functions, HMAC and PBKDF2 against the test vectors of their
//! specifications.

use super::*;
use crate::sha512::tests::hex;

#[track_caller]
fn check(algorithm: Algorithm, message: &[u8], digest: &str) {
    assert_eq!(hash(algorithm, message).as_bytes(), hex(digest), "{algorithm:?}");
}

/// RFC 1321, appendix A.5.
#[test]
fn md5_rfc1321() {
    for (message, digest) in [
        ("", "d41d8cd98f00b204e9800998ecf8427e"),
        ("a", "0cc175b9c0f1b6a831c399e269772661"),
        ("abc", "900150983cd24fb0d6963f7d28e17f72"),
        ("message digest", "f96b697d7cb7938d525a2f31aaf161d0"),
        ("abcdefghijklmnopqrstuvwxyz", "c3fcd3d76192e4007dfb496cca67e13b"),
        ("ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789", "d174ab98d277d9f5a5611c2c9f419d9f"),
        ("12345678901234567890123456789012345678901234567890123456789012345678901234567890", "57edf4a22be3c955ac49da2e2107b67a"),
    ] {
        check(Algorithm::Md5, message.as_bytes(), digest);
    }
}

/// NIST's example documents for FIPS 180-4: one block and two blocks.
#[test]
fn sha_nist_examples() {
    let two = b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq";
    let two_long = b"abcdefghbcdefghicdefghijdefghijkefghijklfghijklmghijklmnhijklmnoijklmnopjklmnopqklmnopqrlmnopqrsmnopqrstnopqrstu";
    check(Algorithm::Sha1, b"abc", "a9993e364706816aba3e25717850c26c9cd0d89d");
    check(Algorithm::Sha1, two, "84983e441c3bd26ebaae4aa1f95129e5e54670f1");
    check(Algorithm::Sha256, b"abc", "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    check(Algorithm::Sha256, two, "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1");
    check(Algorithm::Sha384, b"abc", "cb00753f45a35e8bb5a03d699ac65007272c32ab0eded1631a8b605a43ff5bed8086072ba1e7cc2358baeca134c825a7");
    check(Algorithm::Sha384, two_long, "09330c33f71147e83d192fc782cd1b4753111b173b3b05d22fa08086e3b0f712fcc7c71a557e2db966c3e9fa91746039");
}

/// A million 'a's, the third example of FIPS 180's first versions.
#[test]
fn a_million_a() {
    let message = vec![b'a'; 1_000_000];
    check(Algorithm::Sha1, &message, "34aa973cd4c4daa4f61eeb2bdbad27316534016f");
    check(Algorithm::Sha256, &message, "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0");
    check(
        Algorithm::Sha384,
        &message,
        "9d0e1809716474cb086e834e310a4a1ced149e9c00f248527972cec5704c2a5b07b8b3dc38ecc4ebae97ddd87f3d8985",
    );
}

/// Every length around the padding's edges gives the same digest however
/// the message is cut.
#[test]
fn pieces_and_lengths() {
    let data: Vec<u8> = (0..300u32).map(|i| (i * 31 + 7) as u8).collect();
    for algorithm in Algorithm::ALL {
        for n in 0..data.len() {
            let whole = hash(algorithm, &data[..n]);
            for cut in [0, 1, 55, 56, 63, 64, 65, 111, 112, 127, 128, 129] {
                let (a, b) = data[..n].split_at(cut.min(n));
                let mut h = Hash::new(algorithm);
                h.update(a);
                h.update(b);
                assert_eq!(h.finish().as_bytes(), whole.as_bytes(), "{algorithm:?} {n} bytes cut at {cut}");
            }
        }
    }
}

/// RFC 2202 (MD5 and SHA-1) and RFC 4231 (the SHA-2 functions): a short key
/// and one longer than a block.
#[test]
fn hmac_rfc2202_rfc4231() {
    let check = |algorithm, key: &[u8], data: &str, mac: &str| {
        assert_eq!(hmac(algorithm, key, data.as_bytes()).as_bytes(), hex(mac), "{algorithm:?}");
    };
    let what = "what do ya want for nothing?";
    let long = "Test Using Larger Than Block-Size Key - Hash Key First";
    check(Algorithm::Md5, b"Jefe", what, "750c783e6ab0b503eaa86e310a5db738");
    check(Algorithm::Md5, &[0xaa; 80], long, "6b1ab7fe4bd7bf8f0b62e6ce61b9d0cd");
    check(Algorithm::Sha1, b"Jefe", what, "effcdf6ae5eb2fa2d27416d5f184df9c259a7c79");
    check(Algorithm::Sha1, &[0xaa; 80], long, "aa4ae5e15272d00e95705637ce8a3b55ed402112");
    check(Algorithm::Sha256, b"Jefe", what, "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843");
    check(Algorithm::Sha256, &[0xaa; 131], long, "60e431591ee0b67f0d8a26aacbf5b77f8e0bc6213728c5140546040f0ee37f54");
    check(
        Algorithm::Sha384,
        b"Jefe",
        what,
        "af45d2e376484031617f78d2b58a6b1b9c7ef464f5a01b47e42ec3736322445e8e2240ca5e69e2c78b3239ecfab21649",
    );
    check(
        Algorithm::Sha512,
        b"Jefe",
        what,
        "164b7a7bfcf819e2e395fbe73b56e0a387bd64222e831fd610270cd7ea2505549758bf75c05a994a6d034f65f8f0e6fdcaeab1a34d4a6b4b636e070a38bce737",
    );
    check(
        Algorithm::Sha512,
        &[0xaa; 131],
        long,
        "80b24263c7c1a3ebb71493c1dd7be8b49b46d1f41b4aeec1121b013783f8f3526b56d037e05f2598bd0fd2215d6a1e5295e64f73f63f0aec8b915a985d786598",
    );
}

/// RFC 6070 (SHA-1) and RFC 7914, section 11 (SHA-256).
#[test]
fn pbkdf2_rfc6070_rfc7914() {
    let check = |algorithm, password: &[u8], salt: &[u8], iterations, key: &str| {
        let key = hex(key);
        let mut out = vec![0; key.len()];
        pbkdf2(algorithm, password, salt, iterations, &mut out);
        assert_eq!(out, key, "{algorithm:?} {iterations}");
    };
    check(Algorithm::Sha1, b"password", b"salt", 1, "0c60c80f961f0e71f3a9b524af6012062fe037a6");
    check(Algorithm::Sha1, b"password", b"salt", 2, "ea6c014dc72d6f8ccd1ed92ace1d41f0d8de8957");
    check(Algorithm::Sha1, b"password", b"salt", 4096, "4b007901b765489abead49d926f721d065a429c1");
    check(
        Algorithm::Sha1,
        b"passwordPASSWORDpassword",
        b"saltSALTsaltSALTsaltSALTsaltSALTsalt",
        4096,
        "3d2eec4fe41c849b80c8d83662c0e44a8b291a964cf2f07038",
    );
    check(Algorithm::Sha1, b"pass\0word", b"sa\0lt", 4096, "56fa6aa75548099dcc37d7f03425e0c3");
    check(
        Algorithm::Sha256,
        b"passwd",
        b"salt",
        1,
        "55ac046e56e3089fec1691c22544b605f94185216dde0465e68b9d57c20dacbc49ca9cccf179b645991664b39d77ef317c71b845b1e30bd509112041d3a19783",
    );
}
