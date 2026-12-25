//! Addresses against the host's ntdll.

use super::{format_v4, format_v6, parse_v4, parse_v4_port, parse_v6, parse_v6_port};
use crate::host::func;
use std::string::String;

const V4: &[&str] = &[
    "", ".", "0", "00", "0x", "0x1", "0X1f", "0x1g", "1", "1.", "1.2", "1.2.3", "1.2.3.4", "1.2.3.4.", "1.2.3.4.5", "1.2.3.4x", "1..2", ".1", "x",
    "+1", " 1.2.3.4", "1.2.3.4 ", "010.1.1.1", "08.1.1.1", "0x.1.1.1", "0x7f.1", "1.2.3.08", "1.2.3.0x", "256.1.1.1", "1.256.3.4", "1.2.65535",
    "1.2.65536", "1.16777215", "1.16777216", "4294967295", "4294967296", "1.2.3.4:80", "1.2.3.4:", "1.2.3.4:0", "1.2.3.4:00", "1.2.3.4:07",
    "1.2.3.4:08", "1.2.3.4:0x", "1.2.3.4:0x50", "1.2.3.4:65535", "1.2.3.4:65536", "1.2.3.4:80x", "1.2:5",
];

const V6: &[&str] = &[
    "", ":", "::", ":::", ":1", "1:", "::1", "1::", "::1:", "1::g", "g::", "::g", "1:2:3:4:5:6:7:8", "1:2:3:4:5:6:7", "1:2:3:4:5:6:7:8:9",
    "1:2:3:4:5:6:7:8::", "1:2:3:4:5:6:7::", "1:2:3:4:5:6:7::8", "::2:3:4:5:6:7:8", "1::3:4:5:6:7:8", "1:2:3:4::5:6:7:8", "1::2::3",
    "::ffff:1.2.3.4", "::1.2.3.4", "1:2:3:4:5:6:1.2.3.4", "1:2:3:4:5:6:7:1.2.3.4", "1::2:3:4:5:6.7.8.9", "1::2:3:4:5:6:1.2.3.4",
    "1:2:3:4:5:6::1.2.3.4", "1.2.3.4", "::1.2.3", "::1.2.3.", "::1.2.3.256", "::1.2.3.0004", "::1.2.3.4.5", "::01.2.3.4", "::0x1.2.3.4", "::1a.2",
    "0001::00001", "ABCD::abcd", "::1%5", "::1%05", "::1%0x5", "::1%", "::1%x", "::1%4294967295", "::1%4294967296", "[::1]", "[::1", "::1]",
    "[::1]:80", "[::1]:", "[::1]:0", "[::1]:0x", "[::1]:010", "[::1]:08", "[::1]:x", "[::1]:99999", "[::1]:80:", "[::1%5]:80", "[::1]%5", "[]",
    "[::1]x", "::1.2.3.4%3", "::0x1", "::0X1f", "::0x", "::0xg", "::00x1", "::0x12345", "::0xffffffffff", "::0x1ffffffff", "1:0x5::", "1::0x7:2",
    "1:2:3:4:5:6:7:0x8", "::a0x3", "::0x-5", "::0x0x5",
];

#[test]
fn v4_as_the_host() {
    type Parse = unsafe extern "system" fn(*const u8, u8, *mut *const u8, *mut [u8; 4]) -> i32;
    type ParsePort = unsafe extern "system" fn(*const u8, u8, *mut [u8; 4], *mut u16) -> i32;
    // SAFETY: the functions' signatures.
    let (parse, parse_port): (Parse, ParsePort) = unsafe { (func("ntdll.dll", "RtlIpv4StringToAddressA"), func("ntdll.dll", "RtlIpv4StringToAddressExA")) };
    for text in V4 {
        let z = std::format!("{text}\0");
        for strict in [false, true] {
            let (mut address, mut end) = ([0; 4], z.as_ptr());
            // SAFETY: a NUL-terminated text and room for the answers.
            let good = unsafe { parse(z.as_ptr(), strict.into(), &mut end, &mut address) } >= 0;
            let end = end as usize - z.as_ptr() as usize;
            assert_eq!(parse_v4(text.as_bytes(), strict), if good { Ok((address, end)) } else { Err(end) }, "{text} {strict}");
            let (mut address, mut port) = ([0; 4], 0);
            // SAFETY: as above.
            let good = unsafe { parse_port(z.as_ptr(), strict.into(), &mut address, &mut port) } >= 0;
            let ours = parse_v4_port(text.as_bytes(), strict).and_then(|(address, port)| Some((address, port?)));
            assert_eq!(ours, good.then_some((address, u16::from_be(port))), "{text} {strict}");
        }
    }
}

#[test]
fn v6_as_the_host() {
    type Parse = unsafe extern "system" fn(*const u8, *mut *const u8, *mut [u8; 16]) -> i32;
    type ParsePort = unsafe extern "system" fn(*const u8, *mut [u8; 16], *mut u32, *mut u16) -> i32;
    // SAFETY: the functions' signatures.
    let (parse, parse_port): (Parse, ParsePort) = unsafe { (func("ntdll.dll", "RtlIpv6StringToAddressA"), func("ntdll.dll", "RtlIpv6StringToAddressExA")) };
    for text in V6 {
        let z = std::format!("{text}\0");
        let (mut address, mut end) = ([0; 16], z.as_ptr());
        // SAFETY: a NUL-terminated text and room for the answers.
        let good = unsafe { parse(z.as_ptr(), &mut end, &mut address) } >= 0;
        let end = end as usize - z.as_ptr() as usize;
        assert_eq!(parse_v6(text.as_bytes()), if good { Ok((address, end)) } else { Err(end) }, "{text}");
        let (mut address, mut scope, mut port) = ([0; 16], 0, 0);
        // SAFETY: as above.
        let good = unsafe { parse_port(z.as_ptr(), &mut address, &mut scope, &mut port) } >= 0;
        assert_eq!(parse_v6_port(text.as_bytes()), good.then_some((address, scope, u16::from_be(port))), "{text}");
    }
}

#[test]
fn texts_as_the_host() {
    type Format4 = unsafe extern "system" fn(*const [u8; 4], u16, *mut u8, *mut u32) -> i32;
    type Format6 = unsafe extern "system" fn(*const [u8; 16], u32, u16, *mut u8, *mut u32) -> i32;
    // SAFETY: the functions' signatures.
    let (four, six): (Format4, Format6) = unsafe { (func("ntdll.dll", "RtlIpv4AddressToStringExA"), func("ntdll.dll", "RtlIpv6AddressToStringExA")) };
    let text = |b: &[u8], n: u32| String::from_utf8_lossy(&b[..n as usize - 1]).into_owned();
    let ours = |b: std::vec::Vec<u8>| String::from_utf8(b).unwrap();
    for port in [0u16, 80, 65535] {
        let (mut b, mut n) = ([0u8; 80], 80);
        // SAFETY: an address and room for its text.
        unsafe { four(&[1, 20, 0, 255], port.to_be(), b.as_mut_ptr(), &mut n) };
        assert_eq!(ours(format_v4([1, 20, 0, 255], port)), text(&b, n));
        // Every pattern of zero words, with the words that decide the form.
        for mask in 0..=0xFFu32 {
            for marks in [[1, 2, 3, 4, 5, 6, 7, 8], [1, 2, 3, 4, 0xFFFF, 0xFFFF, 0x102, 0x304], [0xFE80, 2, 3, 4, 0x200, 0x5EFE, 0x102, 0x304]] {
                let mut address = [0u8; 16];
                for (i, word) in marks.iter().enumerate().filter(|(i, _)| mask >> i & 1 != 0) {
                    address[2 * i..2 * i + 2].copy_from_slice(&u16::to_be_bytes(*word));
                }
                let (mut b, mut n) = ([0u8; 80], 80);
                // SAFETY: as above.
                unsafe { six(&address, mask % 3, port.to_be(), b.as_mut_ptr(), &mut n) };
                assert_eq!(ours(format_v6(&address, mask % 3, port)), text(&b, n));
            }
        }
    }
}
