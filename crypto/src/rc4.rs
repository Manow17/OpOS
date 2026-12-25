//! RC4, as described in RFC 6229's references. It is broken; it is here for
//! old programs and files only.

/// The generator's state.
#[derive(Clone)]
pub struct Rc4 {
    permutation: [u8; 256],
    i: u8,
    j: u8,
}

impl Rc4 {
    /// With a key of 1 to 256 bytes.
    pub fn new(key: &[u8]) -> Option<Rc4> {
        if key.is_empty() || key.len() > 256 {
            return None;
        }
        let mut permutation: [u8; 256] = core::array::from_fn(|i| i as u8);
        let mut j = 0u8;
        for (i, key) in (0..256).zip(key.iter().cycle()) {
            j = j.wrapping_add(permutation[i]).wrapping_add(*key);
            permutation.swap(i, j.into());
        }
        Some(Rc4 { permutation, i: 0, j: 0 })
    }

    /// Encrypts or decrypts the next bytes.
    pub fn apply(&mut self, data: &mut [u8]) {
        for byte in data {
            self.i = self.i.wrapping_add(1);
            let a = self.permutation[usize::from(self.i)];
            self.j = self.j.wrapping_add(a);
            let b = self.permutation[usize::from(self.j)];
            self.permutation.swap(self.i.into(), self.j.into());
            *byte ^= self.permutation[usize::from(a.wrapping_add(b))];
        }
    }
}

#[cfg(test)]
#[path = "tests/rc4.rs"]
mod tests;
