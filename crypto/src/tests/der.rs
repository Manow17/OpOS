use super::*;

#[test]
fn elements_in_elements() {
    let bytes = [0x30, 9, 2, 1, 5, 0x30, 0, 4, 2, 7, 8, 0xFF];
    let mut r = Reader::new(&bytes);
    let mut inner = r.within(SEQUENCE).unwrap();
    assert_eq!(r.rest(), [0xFF]);
    assert_eq!(inner.unsigned(), Ok(&[5][..]));
    assert_eq!(inner.optional(OID), Ok(None));
    assert!(inner.within(SEQUENCE).unwrap().is_empty());
    let last = inner.read(OCTET_STRING).unwrap();
    assert_eq!((last.raw, last.content), (&bytes[7..11], &bytes[9..11]));
    assert_eq!(inner.end(), Ok(()));
    assert_eq!(inner.any(), Err(Error::Short));
}

#[test]
fn lengths() {
    let mut long = vec![4, 0x82, 1, 0];
    long.extend([9; 256]);
    assert_eq!(Reader::new(&long).any().unwrap().content.len(), 256);
    assert_eq!(Reader::new(&long[..200]).any(), Err(Error::Short));
    assert_eq!(Reader::new(&[4, 0x82, 1]).any(), Err(Error::Short));
    assert_eq!(Reader::new(&[4, 0x80, 0, 0]).any(), Err(Error::Unexpected));
    assert_eq!(Reader::new(&[4, 0x84, 0xFF, 0xFF, 0xFF, 0xFF]).any(), Err(Error::Short));
    assert_eq!(Reader::new(&[4, 0x85, 0, 0, 0, 0, 1, 1]).any(), Err(Error::Unexpected));
    assert_eq!(Reader::new(&[4]).any(), Err(Error::Short));
}

#[test]
fn numbers_and_bits() {
    assert_eq!(Reader::new(&[2, 2, 0, 200]).unsigned(), Ok(&[200][..]));
    assert_eq!(Reader::new(&[2, 1, 0]).unsigned(), Ok(&[0][..]));
    assert_eq!(Reader::new(&[2, 1, 200]).unsigned(), Err(Error::Unexpected));
    assert_eq!(Reader::new(&[2, 0]).unsigned(), Err(Error::Unexpected));
    assert_eq!(Reader::new(&[3, 2, 5, 0xA0]).bits(), Ok((&[0xA0][..], 5)));
    assert_eq!(Reader::new(&[3, 1, 0]).bits(), Ok((&[][..], 0)));
    for wrong in [&[3, 0][..], &[3, 1, 3], &[3, 2, 8, 1], &[4, 1, 0]] {
        assert_eq!(Reader::new(wrong).bits(), Err(Error::Unexpected));
    }
}
