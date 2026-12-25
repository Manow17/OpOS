use super::*;

fn bytes(hex: &str) -> Vec<u8> {
    (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect()
}

/// Keys of several lengths and their signatures, by another implementation.
fn vectors() -> impl Iterator<Item = (PublicKey, Algorithm, Vec<u8>)> {
    include_str!("rsa_openssl.txt").lines().filter(|l| !l.starts_with('#')).map(|line| {
        let mut parts = line.split(' ');
        let bits: usize = parts.next().unwrap().parse().unwrap();
        let algorithm = match parts.next().unwrap() {
            "md5" => Algorithm::Md5,
            "sha1" => Algorithm::Sha1,
            "sha256" => Algorithm::Sha256,
            "sha384" => Algorithm::Sha384,
            _ => Algorithm::Sha512,
        };
        let exponent: u64 = parts.next().unwrap().parse().unwrap();
        let mut modulus = parts.next().unwrap().to_owned();
        if modulus.len() % 2 != 0 {
            modulus.insert(0, '0');
        }
        let key = PublicKey::new(&bytes(&modulus), &exponent.to_be_bytes()).unwrap();
        assert_eq!(key.len(), bits.div_ceil(8));
        (key, algorithm, bytes(parts.next().unwrap()))
    })
}

#[test]
fn signatures_of_another_implementation() {
    let mut checked = 0;
    for (key, algorithm, signature) in vectors() {
        assert!(key.verifies_message(algorithm, b"OpOS", &signature));
        assert!(!key.verifies_message(algorithm, b"OpoS", &signature));
        for other in Algorithm::ALL {
            assert_eq!(key.verifies_message(other, b"OpOS", &signature), other == algorithm);
        }
        for at in [0, signature.len() / 2, signature.len() - 1] {
            let mut changed = signature.clone();
            changed[at] ^= 4;
            assert!(!key.verifies_message(algorithm, b"OpOS", &changed));
        }
        assert!(!key.verifies_message(algorithm, b"OpOS", &signature[1..]));
        assert!(!key.verifies_message(algorithm, b"OpOS", &[&[0], &signature[..]].concat()));
        checked += 1;
    }
    assert_eq!(checked, 6);
}

/// With exponent 3 a careless check can be fooled: every byte counts.
#[test]
fn padding_is_compared_whole() {
    // A modulus so large that the cube of a small number is not reduced:
    // the cube of 2^k is what stands there.
    let key = PublicKey::new(&[0xFF; 256], &[3]).unwrap();
    let mut input = [0; 256];
    input[200] = 2; // 2^441
    let mut room = [0; 256];
    let cube = key.raise(&input, &mut room).unwrap();
    let mut expected = [0; 256];
    expected[255 - 1323 / 8] = 1 << (1323 % 8);
    assert_eq!(cube, expected);
    assert!(!key.verifies(Algorithm::Sha256, &[0; 32], &input));
}

#[test]
fn numbers_not_below_the_modulus() {
    let (key, algorithm, _) = vectors().next().unwrap();
    assert!(!key.verifies_message(algorithm, b"OpOS", &vec![0xFF; key.len()]));
    assert!(!key.verifies_message(algorithm, b"OpOS", &vec![0; key.len()]));
}

#[test]
fn no_keys() {
    let odd = [0xFF; 128];
    let mut even = odd;
    even[127] = 0xFE;
    assert!(PublicKey::new(&odd, &[1, 0, 1]).is_some());
    assert!(PublicKey::new(&even, &[1, 0, 1]).is_none());
    assert!(PublicKey::new(&odd, &[1]).is_none());
    assert!(PublicKey::new(&odd, &[4]).is_none());
    assert!(PublicKey::new(&odd, &[]).is_none());
    assert!(PublicKey::new(&odd, &[1; 9]).is_none());
    assert!(PublicKey::new(&odd[..63], &[3]).is_none());
    assert!(PublicKey::new(&[0; 128], &[3]).is_none());
    assert!(PublicKey::new(&[], &[3]).is_none());
    assert!(PublicKey::new(&[0xFF; 2049], &[3]).is_none());
}
