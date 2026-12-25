//! RC4 against RFC 6229 and Windows.

use super::*;
use crate::sha512::tests::hex;

#[test]
fn rfc_6229() {
    for (key, stream) in [
        ("0102030405", "b2396305f03dc027ccc3524a0a1118a8"),
        // Measured on Windows.
        ("000102030405060708090a0b0c0d0e0f", "e99c40f947e219cc06db97c60edd2a4fd371815f"),
        ("00010203040000000000000000000000", "21af2f43b97dbfe52057ccfc96d000533ec2a6f3"),
    ] {
        let stream = hex(stream);
        let mut whole = vec![0; stream.len()];
        Rc4::new(&hex(key)).unwrap().apply(&mut whole);
        assert_eq!(whole, stream);
        let mut parts = vec![0; stream.len()];
        let mut rc4 = Rc4::new(&hex(key)).unwrap();
        parts.chunks_mut(3).for_each(|part| rc4.apply(part));
        assert_eq!(parts, stream);
    }
}

#[test]
fn key_lengths() {
    assert!(Rc4::new(&[]).is_none());
    assert!(Rc4::new(&[1; 256]).is_some());
    assert!(Rc4::new(&[1; 257]).is_none());
}
