//! GUIDs: the names of interfaces and classes.

/// A GUID as it lies in memory.
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Guid {
    pub a: u32,
    pub b: u16,
    pub c: u16,
    pub d: [u8; 8],
}

/// The GUID written `BCDE0395-E52F-467C-8E3D-C4579291692E`. Meant for
/// constants, where a text that is not a GUID does not build.
pub const fn guid(text: &str) -> Guid {
    let t = text.as_bytes();
    assert!(t.len() == 36, "a GUID is 36 characters");
    assert!(t[8] == b'-' && t[13] == b'-' && t[18] == b'-' && t[23] == b'-', "a GUID's groups have 8, 4, 4, 4 and 12 digits");
    let mut d = [0; 8];
    let mut i = 0;
    while i < 8 {
        // Two bytes in the fourth group, six in the fifth.
        d[i] = hex(t, if i < 2 { 19 } else { 20 } + 2 * i, 2) as u8;
        i += 1;
    }
    Guid { a: hex(t, 0, 8), b: hex(t, 9, 4) as u16, c: hex(t, 14, 4) as u16, d }
}

/// The number in `digits` hexadecimal digits of `t` from `at`.
const fn hex(t: &[u8], at: usize, digits: usize) -> u32 {
    let mut value = 0;
    let mut i = at;
    while i < at + digits {
        let digit = match t[i] {
            c @ b'0'..=b'9' => c - b'0',
            c @ b'A'..=b'F' => c - b'A' + 10,
            c @ b'a'..=b'f' => c - b'a' + 10,
            _ => panic!("not a hexadecimal digit in a GUID"),
        };
        value = value << 4 | digit as u32;
        i += 1;
    }
    value
}
