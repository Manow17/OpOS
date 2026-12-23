//! The system keyboard's objects: one for each key, whose offset and
//! instance are its DIK code, as Windows 11 lists them for the US layout.

use crate::mouse::object;
use crate::object::*;
use alloc::vec::Vec;

/// What DIDEVCAPS counts: the named keys and [`UNNAMED`].
pub const KEYS: u32 = 128;
/// A key that exists but is not listed, since the US layout has no name
/// for it (ABNT_C1).
pub const UNNAMED: u32 = 0x73;

/// The keys by DIK code.
#[rustfmt::skip]
const NAMES: &[(u8, &str)] = &[
    (0x01, "Esc"), (0x02, "1"), (0x03, "2"), (0x04, "3"), (0x05, "4"), (0x06, "5"), (0x07, "6"), (0x08, "7"),
    (0x09, "8"), (0x0A, "9"), (0x0B, "0"), (0x0C, "-"), (0x0D, "="), (0x0E, "Backspace"), (0x0F, "Tab"),
    (0x10, "Q"), (0x11, "W"), (0x12, "E"), (0x13, "R"), (0x14, "T"), (0x15, "Y"), (0x16, "U"), (0x17, "I"),
    (0x18, "O"), (0x19, "P"), (0x1A, "["), (0x1B, "]"), (0x1C, "Enter"), (0x1D, "Ctrl"), (0x1E, "A"), (0x1F, "S"),
    (0x20, "D"), (0x21, "F"), (0x22, "G"), (0x23, "H"), (0x24, "J"), (0x25, "K"), (0x26, "L"), (0x27, ";"),
    (0x28, "'"), (0x29, "`"), (0x2A, "Shift"), (0x2B, "\\"), (0x2C, "Z"), (0x2D, "X"), (0x2E, "C"), (0x2F, "V"),
    (0x30, "B"), (0x31, "N"), (0x32, "M"), (0x33, ","), (0x34, "."), (0x35, "/"), (0x36, "Right Shift"), (0x37, "*"),
    (0x38, "Alt"), (0x39, "Space"), (0x3A, "Caps Lock"), (0x3B, "F1"), (0x3C, "F2"), (0x3D, "F3"), (0x3E, "F4"),
    (0x3F, "F5"), (0x40, "F6"), (0x41, "F7"), (0x42, "F8"), (0x43, "F9"), (0x44, "F10"), (0x45, "Num Lock"),
    (0x46, "Scroll Lock"), (0x47, "Num 7"), (0x48, "Num 8"), (0x49, "Num 9"), (0x4A, "-"), (0x4B, "Num 4"),
    (0x4C, "Num 5"), (0x4D, "Num 6"), (0x4E, "+"), (0x4F, "Num 1"), (0x50, "Num 2"), (0x51, "Num 3"), (0x52, "Num 0"),
    (0x53, "Num Del"), (0x56, "\\"), (0x57, "F11"), (0x58, "F12"), (0x7E, "F15"), (0x90, "Prev Track"),
    (0x99, "Next Track"), (0x9C, "Num Enter"), (0x9D, "Right Ctrl"), (0xA0, "Mute"), (0xA1, "Calculator"),
    (0xA2, "Play/Pause"), (0xA4, "Media Stop"), (0xAE, "Volume -"), (0xB0, "Volume +"), (0xB2, "Web/Home"),
    (0xB5, "Num /"), (0xB7, "Prnt Scrn"), (0xB8, "Right Alt"), (0xC5, "Pause"), (0xC7, "Home"), (0xC8, "Up"),
    (0xC9, "Page Up"), (0xCB, "Left"), (0xCD, "Right"), (0xCF, "End"), (0xD0, "Down"), (0xD1, "Page Down"),
    (0xD2, "Insert"), (0xD3, "Delete"), (0xDB, "Left Windows"), (0xDC, "Right Windows"), (0xDD, "Application"),
    (0xDE, "Power"), (0xDF, "Sleep"), (0xE3, "Wake"), (0xE5, "Search"), (0xE6, "Favorites"), (0xE7, "Refresh"),
    (0xE8, "Web Stop"), (0xE9, "Forward"), (0xEA, "Back"), (0xEB, "My Computer"), (0xEC, "Mail"), (0xED, "Media"),
];

/// The keys in order; [`UNNAMED`] is the one without a name.
pub fn objects() -> Vec<Object> {
    let mut keys: Vec<(u32, &str)> = NAMES.iter().map(|&(dik, name)| (u32::from(dik), name)).collect();
    let at = keys.partition_point(|&(dik, _)| dik < UNNAMED);
    keys.insert(at, (UNNAMED, ""));
    keys.into_iter().map(|(dik, name)| object(GUID_KEY, dik, dik << 8 | PSHBUTTON, 0, name.into())).collect()
}

const VK_PAUSE: u16 = 0x13;
/// Raw input's virtual key for what is part of another key's sequence.
const VK_NONE: u16 = 0xFF;

/// The DIK code of a key of raw input: its scan code (set 1), with bit 7
/// for the ones after 0xE0. Pause's own scan code is Num Lock's, so its
/// virtual key tells.
pub fn dik(make: u16, e0: bool, key: u16) -> Option<u8> {
    match (make, key) {
        (_, VK_PAUSE) => Some(0xC5),
        (_, VK_NONE) => None,
        (0x01..=0x7F, _) => Some(make as u8 | if e0 { 0x80 } else { 0 }),
        _ => None,
    }
}

/// The object of a key: its place in [`objects`].
pub fn index(dik: u8) -> Option<usize> {
    let named = NAMES.binary_search_by_key(&dik, |&(key, _)| key);
    match named {
        Ok(i) => Some(i + usize::from(u32::from(dik) > UNNAMED)),
        Err(i) if u32::from(dik) == UNNAMED => Some(i),
        Err(_) => None,
    }
}

/// DIPROP_SCANCODE: the scan code with its prefix in the low byte.
pub fn scan_code(dik: u32) -> u32 {
    match dik {
        // Windows gives these two the other way round.
        0x45 => 0x45_1DE1,
        0xC5 => 0x45,
        0x80.. => (dik & 0x7F) << 8 | 0xE0,
        _ => dik,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_in_order_and_counted() {
        let keys = objects();
        assert_eq!(keys.len() as u32, KEYS);
        assert!(keys.windows(2).all(|k| k[0].offset < k[1].offset));
        assert!(keys.iter().all(|k| k.kind == k.offset << 8 | PSHBUTTON && k.name.is_empty() == (k.offset == UNNAMED)));
    }

    #[test]
    fn keys_are_found() {
        let keys = objects();
        for dik in 0..=255 {
            assert_eq!(index(dik), keys.iter().position(|k| k.offset == u32::from(dik)));
        }
    }

    #[test]
    fn scan_codes_become_keys() {
        assert_eq!(dik(0x1E, false, 0x41), Some(0x1E));
        assert_eq!(dik(0x1C, true, 0x0D), Some(0x9C));
        assert_eq!(dik(0x45, false, 0x90), Some(0x45));
        assert_eq!(dik(0x1D, false, VK_PAUSE), Some(0xC5));
        assert_eq!(dik(0x2A, true, VK_NONE), None);
        assert_eq!(dik(0, false, 0), None);
        assert_eq!(scan_code(0x9C), 0x1CE0);
    }
}
