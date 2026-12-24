//! The modules of a QR code back to its text: the reverse of
//! `opos_probe::qr`, with the errors its correction allows.

use opos_probe::qr::{self, Cut, Layout};

/// Powers of 2 in the field, twice over, and their logarithms.
struct Field {
    power: [u8; 510],
    log: [usize; 256],
}

impl Field {
    fn new() -> Field {
        let mut f = Field { power: [0; 510], log: [0; 256] };
        let mut x = 1;
        for i in 0..255 {
            (f.power[i], f.power[i + 255], f.log[usize::from(x)]) = (x, x, i);
            x = qr::multiply(x, 2);
        }
        f
    }

    /// `x` times 2 to the `n`.
    fn shift(&self, x: u8, n: usize) -> u8 {
        if x == 0 { 0 } else { self.power[self.log[usize::from(x)] + n % 255] }
    }

    fn divide(&self, a: u8, b: u8) -> u8 {
        self.shift(a, 255 - self.log[usize::from(b)])
    }

    /// The polynomial's value (lowest term first) at 2 to the `n`.
    fn value(&self, polynomial: &[u8], n: usize) -> u8 {
        polynomial.iter().enumerate().fold(0, |sum, (i, &c)| sum ^ self.shift(c, i * (n % 255)))
    }

    /// Repairs a block whose last `count` codewords are correction; how many
    /// were wrong, `None` if too many.
    fn correct(&self, block: &mut [u8], count: usize) -> Option<usize> {
        let reversed: Vec<u8> = block.iter().rev().copied().collect();
        let syndromes: Vec<u8> = (0..count).map(|i| self.value(&reversed, i)).collect();
        if syndromes.iter().all(|&s| s == 0) {
            return Some(0);
        }
        // Berlekamp and Massey: the shortest recurrence of the syndromes.
        let (mut locator, mut before) = (vec![1u8], vec![1u8]);
        let (mut errors, mut since, mut old) = (0, 1, 1u8);
        for n in 0..count {
            let off = (0..=errors.min(locator.len() - 1)).fold(0, |s, i| s ^ qr::multiply(locator[i], syndromes[n - i]));
            if off == 0 {
                since += 1;
                continue;
            }
            let factor = self.divide(off, old);
            let kept = locator.clone();
            locator.resize(locator.len().max(before.len() + since), 0);
            for (i, &b) in before.iter().enumerate() {
                locator[i + since] ^= qr::multiply(factor, b);
            }
            if 2 * errors <= n {
                (errors, before, old, since) = (n + 1 - errors, kept, off, 1);
            } else {
                since += 1;
            }
        }
        if errors > count / 2 {
            return None;
        }
        // Forney: where each error is and what it did.
        let product: Vec<u8> = (0..count)
            .map(|n| (0..=n.min(locator.len() - 1)).fold(0, |s, i| s ^ qr::multiply(locator[i], syndromes[n - i])))
            .collect();
        let slope: Vec<u8> = locator.iter().enumerate().skip(1).map(|(i, &c)| if i % 2 == 1 { c } else { 0 }).collect();
        let mut found = 0;
        for place in 0..reversed.len() {
            let inverse = 255 - place;
            if self.value(&locator, inverse) != 0 {
                continue;
            }
            let below = self.value(&slope, inverse);
            if below == 0 {
                return None;
            }
            let last = block.len() - 1;
            block[last - place] ^= self.shift(self.divide(self.value(&product, inverse), below), place);
            found += 1;
        }
        let repaired: Vec<u8> = block.iter().rev().copied().collect();
        (found == errors && (0..count).all(|i| self.value(&repaired, i) == 0)).then_some(found)
    }
}

/// The bytes of the code whose module at (x, y) is dark as `dark` says, and
/// how many codewords were wrong.
pub fn text(version: usize, dark: impl Fn(usize, usize) -> bool) -> Result<(Vec<u8>, usize), &'static str> {
    let layout = Layout::of(version);
    let read = |places: &[(usize, usize)]| places.iter().rev().fold(0u32, |bits, &(x, y)| bits << 1 | u32::from(dark(x, y)));
    let copies = qr::format_places(layout.size).map(|places| read(&places));
    let (far, mask) = (0..8).flat_map(|mask| copies.map(|c| ((c ^ qr::format_bits(mask)).count_ones(), mask))).min().unwrap();
    if far > 3 {
        return Err("its format is unreadable, or it is none of the probe's codes");
    }
    let words: Vec<u8> = layout
        .path
        .chunks_exact(8)
        .map(|bits| bits.iter().fold(0, |word, &(x, y)| word << 1 | u8::from(dark(x, y) != qr::masked(mask, x, y))))
        .collect();
    let cut = Cut::of(version);
    let mut blocks: Vec<Vec<u8>> = (0..cut.blocks).map(|b| vec![0; cut.length(b) + cut.correction]).collect();
    for (word, (block, at)) in words.iter().zip(cut.order()) {
        blocks[block][at] = *word;
    }
    let field = Field::new();
    let mut wrong = 0;
    let mut data = Vec::new();
    for block in &mut blocks {
        wrong += field.correct(block, cut.correction).ok_or("too much of it is unreadable")?;
        data.extend_from_slice(&block[..block.len() - cut.correction]);
    }
    let bits = |from: usize, count: usize| (from..from + count).fold(0usize, |v, i| v << 1 | usize::from(data[i / 8] >> (7 - i % 8) & 1));
    let count = qr::count_bits(version);
    let length = bits(4, count);
    if bits(0, 4) != qr::MODE_BYTES as usize || length > qr::capacity(version) {
        return Err("it is none of the probe's codes");
    }
    Ok(((0..length).map(|i| bits(4 + count + 8 * i, 8) as u8).collect(), wrong))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_of_every_length_come_back_with_errors_in_them() {
        let mut seed = 1u32;
        let mut random = |below: usize| {
            seed = seed.wrapping_mul(0x915F_77F5).wrapping_add(0x3C6E_F35F);
            (seed >> 8) as usize % below
        };
        for length in [1, 13, 14, 100, 213, 214, 500, 666, 1200] {
            let said: Vec<u8> = (0..length).map(|_| random(95) as u8 + 32).collect();
            let code = qr::encode(&said).unwrap();
            assert_eq!(text(code.version, |x, y| code.dark(x, y)), Ok((said.clone(), 0)));
            // As many wrong codewords as a block can have, all in one.
            let (cut, layout) = (Cut::of(code.version), Layout::of(code.version));
            let block = random(cut.blocks);
            let mut hurt = code.clone();
            let words: Vec<usize> = cut.order().iter().enumerate().filter(|(_, (b, _))| *b == block).map(|(i, _)| i).collect();
            let many = cut.correction / 2;
            for word in words.iter().skip(random(3)).step_by(2).take(many) {
                let (x, y) = layout.path[word * 8 + random(8)];
                hurt.modules[y * code.size + x] ^= true;
            }
            for (x, y) in &qr::format_places(code.size)[random(2)][3..6] {
                hurt.modules[y * code.size + x] ^= true;
            }
            let (back, wrong) = text(code.version, |x, y| hurt.dark(x, y)).unwrap();
            assert_eq!(back, said);
            assert!(wrong <= many && wrong * 2 >= many.min(words.len() / 2), "{wrong} of {many}");
        }
    }

    #[test]
    fn too_many_errors_are_no_text() {
        let code = qr::encode(&[b'a'; 300]).unwrap();
        let layout = Layout::of(code.version);
        let mut hurt = code.clone();
        for &(x, y) in layout.path.iter().step_by(6) {
            hurt.modules[y * code.size + x] ^= true;
        }
        assert!(text(code.version, |x, y| hurt.dark(x, y)).is_err());
        assert!(text(code.version, |_, _| false).is_err());
    }
}
