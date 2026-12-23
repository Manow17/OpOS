//! A shader's text (`opos-shader`): what random shaders look like, broken
//! word by word. What the reader takes must be valid, and the same again
//! after it was written and read once more.

use crate::engine::{Memory, Target, bucket, features, sig};
use crate::rng::Rng;
use opos_shader::random::{Plan, shader};
use opos_shader::{Op, Shader, check, read, write};

pub fn targets() -> Vec<Box<dyn Target>> {
    vec![Box::new(Text)]
}

struct Text;

/// One to three words dropped, repeated, exchanged, or taken from `other`.
fn break_words(r: &mut Rng, text: &str, other: &str) -> String {
    let mut words: Vec<&str> = text.split_inclusive(char::is_whitespace).collect();
    let others: Vec<&str> = other.split_inclusive(char::is_whitespace).collect();
    for _ in 0..1 + r.below(3) {
        if words.is_empty() {
            break;
        }
        let (i, j) = (r.below(words.len()), r.below(words.len()));
        match r.below(5) {
            0 => drop(words.remove(i)),
            1 => words.insert(i, words[j]),
            2 => words.swap(i, j),
            3 => words[i] = *r.pick(&others),
            // A value made elsewhere, or nowhere.
            _ => words[i] = words[j..].iter().find(|w| w.starts_with('v')).unwrap_or(&"v4294967295 "),
        }
    }
    words.concat()
}

fn gen_text(r: &mut Rng) -> String {
    let mut fresh = || {
        let seed = r.next();
        write(&shader(seed, &Plan { steps: 1 + (seed % 24) as u32, ..Plan::any(seed) }))
    };
    let (text, other) = (fresh(), fresh());
    if r.one_in(4) { text } else { break_words(r, &text, &other) }
}

/// Which operations a shader has, and how many blocks.
fn shape(s: &Shader) -> Vec<u64> {
    let operation = |op: &Op| crate::engine::variant(&format!("{op:?}"));
    let mut kinds: Vec<u64> = s.blocks.iter().flatten().map(|i| operation(&i.op)).collect();
    kinds.sort_unstable();
    kinds.dedup();
    kinds.push(sig(&[bucket(s.blocks.len()), s.stage as u64]));
    kinds
}

impl Target for Text {
    fn name(&self) -> &'static str {
        "shader"
    }

    fn generate(&mut self, r: &mut Rng) -> Vec<u8> {
        gen_text(r).into_bytes()
    }

    fn run(&mut self, input: &[u8]) -> Vec<u64> {
        let s = match read(&String::from_utf8_lossy(input)) {
            Ok(s) => s,
            Err(e) => return vec![sig(&format!("{e:?}").bytes().map(u64::from).collect::<Vec<_>>())],
        };
        assert_eq!(check(&s), Ok(()), "an invalid shader was read");
        assert_eq!(read(&write(&s)).as_ref(), Ok(&s), "another shader came back");
        features(&shape(&s))
    }

    fn max_input(&self) -> usize {
        16 * 1024
    }

    fn memory(&self) -> Memory {
        // Two shaders of a few thousand words, and their text.
        Memory::PerInput(4 << 20)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn some_texts_are_read_and_some_refused() {
        let mut r = Rng::new(5);
        let good = (0..2000).filter(|_| {
            let text = gen_text(&mut r);
            Text.run(text.as_bytes());
            read(&text).is_ok()
        });
        assert!((400..1600).contains(&good.count()));
    }
}
