//! Commands and states as 32-bit words, and the fields in them.

/// A field of a command or a state.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Field {
    pub word: u8,
    /// The lowest bit, and how many there are; they may reach into the next
    /// word.
    pub bit: u8,
    pub width: u8,
    /// An address or offset, given whole: the bits below `bit` are 0 and not
    /// stored.
    pub address: bool,
}

/// A command or a state: its first word without fields (0 for a state), its
/// length, and the fields used here by the manual's names.
pub struct Form {
    pub name: &'static str,
    pub head: u32,
    pub words: u8,
    pub fields: &'static [(&'static str, Field)],
}

/// Writes `value` into its place in `words`.
pub fn set(words: &mut [u32], field: Field, value: u64) {
    let value = if field.address {
        assert!(value & ((1 << field.bit) - 1) == 0, "an address less aligned than its field: {value:#x}");
        // Those above 48 bits repeat bit 47, and are not looked at.
        value >> field.bit
    } else {
        value
    };
    let mask = if field.width == 64 { u64::MAX } else { (1 << field.width) - 1 };
    assert!(value & !mask == 0, "{value:#x} does not fit in {field:?}");
    let (at, mask, value) = (usize::from(field.word), u128::from(mask) << field.bit, u128::from(value) << field.bit);
    for (i, word) in words[at..].iter_mut().enumerate().take(4) {
        let part = |v: u128| (v >> (32 * i)) as u32;
        *word = *word & !part(mask) | part(value);
    }
}

/// What stands in a field's place in `words`: the inverse of [`set`].
pub fn get(words: &[u32], field: Field) -> u64 {
    let at = usize::from(field.word);
    let all = words[at..].iter().take(4).enumerate().fold(0, |all, (i, &w)| all | u128::from(w) << (32 * i));
    let mask = if field.width == 64 { u64::MAX } else { (1 << field.width) - 1 };
    let value = (all >> field.bit) as u64 & mask;
    if field.address { value << field.bit } else { value }
}

/// Words being filled in.
pub struct Fill<'a>(pub &'a mut [u32]);

impl Fill<'_> {
    pub fn set(&mut self, field: Field, value: impl Into<u64>) -> &mut Self {
        set(self.0, field, value.into());
        self
    }

    pub fn float(&mut self, field: Field, value: f32) -> &mut Self {
        self.set(field, value.to_bits())
    }

    /// A signed number.
    pub fn signed(&mut self, field: Field, value: i32) -> &mut Self {
        let mask = (1u64 << field.width) - 1;
        self.set(field, value as i64 as u64 & mask)
    }

    /// Several switches at once.
    pub fn on(&mut self, fields: &[Field]) -> &mut Self {
        for &f in fields {
            self.set(f, 1u32);
        }
        self
    }
}

/// A state of `N` words.
pub fn state<const N: usize>(fill: impl FnOnce(&mut Fill)) -> [u32; N] {
    let mut words = [0; N];
    fill(&mut Fill(&mut words));
    words
}

/// Adds a command to others and returns where it is.
pub fn put(words: &mut alloc::vec::Vec<u32>, form: &Form, fill: impl FnOnce(&mut Fill)) -> usize {
    let at = words.len();
    words.resize(at + usize::from(form.words), 0);
    words[at] = form.head;
    fill(&mut Fill(&mut words[at..]));
    at
}
