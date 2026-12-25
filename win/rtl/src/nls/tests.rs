//! Differential tests against the host's kernel32 NLS functions.

use super::*;

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn MultiByteToWideChar(cp: u32, flags: u32, src: *const u8, n: i32, dst: *mut u16, m: i32) -> i32;
    fn WideCharToMultiByte(cp: u32, flags: u32, src: *const u16, n: i32, dst: *mut u8, m: i32, default: *const u8, used: *mut i32) -> i32;
    fn GetStringTypeW(kind: u32, src: *const u16, n: i32, out: *mut u16) -> i32;
}

fn theirs_decode(cp: u32, flags: u32, b: &[u8]) -> Option<Vec<u16>> {
    let mut out = vec![0u16; b.len() * 2 + 4];
    // SAFETY: valid buffers.
    let n = unsafe { MultiByteToWideChar(cp, flags, b.as_ptr(), b.len() as i32, out.as_mut_ptr(), out.len() as i32) };
    (n > 0 || b.is_empty()).then(|| {
        out.truncate(n.max(0) as usize);
        out
    })
}

fn ours_decode(cp: u32, flags: u32, b: &[u8]) -> Option<Vec<u16>> {
    let mut v = Vec::new();
    decode(cp, b, flags, |u| v.push(u)).ok().map(|_| v)
}

#[test]
fn single_byte_code_pages_match() {
    let all: Vec<u8> = (0..=255).collect();
    for cp in [1252, 437, 850, 20127, 28591] {
        assert_eq!(ours_decode(cp, 0, &all), theirs_decode(cp, 0, &all), "decode cp {cp}");
        // Every BMP character, encoded without best-fit mapping and with it.
        let wide: Vec<u16> = (0..=0xFFFFu32).filter(|c| !(0xD800..0xE000).contains(c)).map(|c| c as u16).collect();
        for flags in [NO_BEST_FIT, 0] {
            let mut theirs = vec![0u8; wide.len()];
            let mut used = 0;
            // SAFETY: valid buffers.
            let n = unsafe { WideCharToMultiByte(cp, flags, wide.as_ptr(), wide.len() as i32, theirs.as_mut_ptr(), theirs.len() as i32, std::ptr::null(), &mut used) };
            theirs.truncate(n as usize);
            let mut ours = Vec::new();
            let (_, our_used) = encode(cp, &wide, flags, None, |b| ours.push(b)).unwrap();
            let first = ours.iter().zip(&theirs).position(|(a, b)| a != b);
            assert!(first.is_none() && ours.len() == theirs.len(), "encode cp {cp}, flags {flags:x}: first difference at U+{:04X}", first.map_or(0, |i| wide[i]));
            assert_eq!(our_used, used != 0);
        }
    }
}

#[test]
fn a_near_character_is_not_the_default() {
    for (c, default, byte, missing) in [(0x100, None, b'A', false), (0x100, Some(b'A'), b'A', false), (0xFF1F, None, b'?', true), (0x4E00, Some(b'#'), b'#', true)] {
        let (mut used, mut theirs) = (0, [0u8; 2]);
        // SAFETY: valid pointers.
        let n = unsafe { WideCharToMultiByte(1252, 0, &c, 1, theirs.as_mut_ptr(), 2, default.as_ref().map_or(std::ptr::null(), std::ptr::from_ref), &mut used) };
        assert_eq!((n, theirs[0], used != 0), (1, byte, missing), "U+{c:04X} on Windows");
        let mut ours = Vec::new();
        assert_eq!(encode(1252, &[c], 0, default, |b| ours.push(b)), Ok((1, missing)));
        assert_eq!(ours, [byte]);
    }
}

#[test]
fn utf8_matches_including_invalid_input() {
    let mut cases: Vec<Vec<u8>> = vec![
        b"plain".to_vec(),
        "caf\u{e9} \u{20AC} \u{1F600}".as_bytes().to_vec(),
        vec![0xC0, 0x80],
        vec![0xE0, 0x80, 0x80],
        vec![0xED, 0xA0, 0x80],
        vec![0xF4, 0x90, 0x80, 0x80],
        vec![0xE2, 0x82],
        vec![0xE2, 0x82, 0x41],
        vec![0x80, 0x41],
        vec![0xFF, 0xFE, 0x41],
        vec![0xF0, 0x9F, 0x98],
        vec![0xC3],
    ];
    let mut x = 0x1234_5678_9ABCu64;
    for _ in 0..20000 {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        let len = (x % 9) as usize;
        cases.push((0..len).map(|k| (x >> (k * 7)) as u8).collect());
    }
    for c in &cases {
        assert_eq!(ours_decode(UTF8, 0, c), theirs_decode(UTF8, 0, c), "{c:02X?}");
        assert_eq!(ours_decode(UTF8, ERR_INVALID_CHARS, c).is_some(), theirs_decode(UTF8, ERR_INVALID_CHARS, c).is_some(), "strict {c:02X?}");
    }
    // Encoding, lone surrogates included.
    for w in [vec![0x41u16, 0xD800, 0x42], vec![0xDC00], vec![0xD83D, 0xDE00], vec![0xE9, 0x20AC, 0xFFFF]] {
        let mut theirs = vec![0u8; 64];
        // SAFETY: valid buffers.
        let n = unsafe { WideCharToMultiByte(UTF8, 0, w.as_ptr(), w.len() as i32, theirs.as_mut_ptr(), 64, std::ptr::null(), std::ptr::null_mut()) };
        theirs.truncate(n as usize);
        let mut ours = Vec::new();
        encode(UTF8, &w, 0, None, |b| ours.push(b)).unwrap();
        assert_eq!(ours, theirs, "{w:04X?}");
    }
}

#[test]
fn character_types_of_latin_text_match() {
    // The classes C programs ask about (isalpha, isspace...) for Latin-1
    // and the common Latin, Greek and Cyrillic letters.
    // Latin-1, Latin Extended-A/B and the characters of code pages 1252
    // and 437 above 0x7F.
    let mut chars: Vec<u16> = (0..0x250).collect();
    for b in 0x80..=0xFFu8 {
        chars.push(sb_to_wide(1252, b));
        chars.push(sb_to_wide(437, b));
    }
    let mut theirs = vec![0u16; chars.len()];
    // SAFETY: valid buffers. CT_CTYPE1 = 1.
    unsafe { GetStringTypeW(1, chars.as_ptr(), chars.len() as i32, theirs.as_mut_ptr()) };
    let bad: Vec<String> = chars.iter().enumerate().filter(|&(i, &c)| ctype1(c) != theirs[i]).map(|(i, &c)| format!("U+{c:04X}: ours {:#06x}, Windows {:#06x}", ctype1(c), theirs[i])).collect();
    assert!(bad.is_empty(), "{} differences:
{}", bad.len(), bad.join("
"));
}

#[test]
fn case_of_every_character_matches() {
    // SAFETY: WCHAR RtlUpcaseUnicodeChar(WCHAR), and the other likewise.
    let (up, down): (unsafe extern "system" fn(u16) -> u16, unsafe extern "system" fn(u16) -> u16) =
        unsafe { (crate::host::func("ntdll.dll", "RtlUpcaseUnicodeChar"), crate::host::func("ntdll.dll", "RtlDowncaseUnicodeChar")) };
    for c in 0..=u16::MAX {
        // SAFETY: plain calls.
        let theirs = unsafe { (up(c), down(c)) };
        assert_eq!((upper(c), lower(c)), theirs, "{c:#06x}");
    }
}
