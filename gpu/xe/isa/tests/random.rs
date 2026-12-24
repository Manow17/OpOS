//! Bytes that nobody wrote: an error, or an instruction that is those bytes.

use opos_xe_isa::{decode, encode, forms, show};

struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

/// Whether they were an instruction.
fn read(bytes: [u8; 16]) -> bool {
    let Ok(instr) = decode(&bytes) else { return false };
    assert_eq!(encode(&instr), Ok(bytes), "{instr:?}");
    assert!(!show(&instr).contains('?'), "{}", show(&instr));
    true
}

#[test]
fn any_bytes() {
    let mut r = Random(0x0905_8016);
    for _ in 0..1_000_000 {
        let bytes = (u128::from(r.next()) << 64 | u128::from(r.next())).to_le_bytes();
        read(bytes);
    }
}

/// Forms with a few bits turned, which reach much further.
#[test]
fn nearly_instructions() {
    let forms: Vec<u128> = forms().iter().map(|f| u128::from_le_bytes(encode(f).unwrap())).collect();
    let mut r = Random(0x0905_8017);
    let mut read_back = 0;
    for _ in 0..1_000_000 {
        let mut bits = forms[r.below(forms.len())];
        for _ in 0..=r.below(4) {
            bits ^= 1 << r.below(128);
        }
        read_back += usize::from(read(bits.to_le_bytes()));
    }
    assert!((100_000..900_000).contains(&read_back), "{read_back} of a million are instructions");
}

/// Every bit of every opcode's first form: turned, it is another instruction
/// or an error, never the same one.
#[test]
fn every_bit_says_something() {
    let mut last = None;
    for form in forms() {
        if last.replace(form.op) == Some(form.op) {
            continue;
        }
        let bits = u128::from_le_bytes(encode(&form).unwrap());
        for bit in 0..128 {
            assert_ne!(decode(&(bits ^ 1 << bit).to_le_bytes()), Ok(form), "bit {bit} of {}", show(&form));
        }
    }
}
