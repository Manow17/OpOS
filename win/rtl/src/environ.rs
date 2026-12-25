//! Variables in a text: `%NAME%`.

use alloc::vec::Vec;

/// Replaces each `%NAME%` in `text` with what `value` has for the name;
/// unknown names stay as they are.
pub fn expand(text: &[u16], value: impl Fn(&[u16]) -> Option<Vec<u16>>) -> Vec<u16> {
    const MARK: u16 = b'%' as u16;
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.iter().position(|&c| c == MARK) {
        out.extend_from_slice(&rest[..start]);
        rest = &rest[start..];
        let Some(length) = rest[1..].iter().position(|&c| c == MARK) else { break };
        let name = &rest[1..1 + length];
        match (!name.is_empty()).then(|| value(name)).flatten() {
            Some(value) => {
                out.extend(value);
                rest = &rest[length + 2..];
            }
            // The mark at the end may start another name.
            None => {
                out.extend_from_slice(&rest[..1 + length]);
                rest = &rest[1 + length..];
            }
        }
    }
    out.extend_from_slice(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::expand;
    use std::string::String;
    use std::vec::Vec;

    #[test]
    fn names() {
        let value = |name: &[u16]| (String::from_utf16_lossy(name) == "A").then(|| "b%".encode_utf16().collect());
        for (text, expected) in [("", ""), ("x", "x"), ("%A%", "b%"), ("1%A%2%A%", "1b%2b%"), ("%", "%"), ("%%", "%%"), ("%B%A%", "%Bb%"), ("%A", "%A"), ("%B%", "%B%")] {
            let text: Vec<u16> = text.encode_utf16().collect();
            assert_eq!(String::from_utf16(&expand(&text, value)).unwrap(), expected);
        }
    }
}
