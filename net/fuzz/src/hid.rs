//! The HID report descriptors' target (`opos-hid`): descriptors made of
//! their items, each run checked for what holds of every one accepted: the
//! limits, fields that follow each other in their report, and values that
//! read back as written with no other bit changed. One that is a gamepad's
//! is also read as one.

use crate::engine::{Memory, Target, bucket, features, sig, variant};
use crate::rng::Rng;
use opos_hid::pad::{MAX_OUTPUT, Pad};
use opos_hid::{Descriptor, Field, MAX_COLLECTIONS, MAX_DESCRIPTOR, MAX_FIELDS, MAX_REPORT_BITS, MAX_USAGES, VARIABLE, parse};

pub fn targets() -> Vec<Box<dyn Target>> {
    vec![Box::new(Hid)]
}

struct Hid;

/// A short item: the fewest bytes its data needs (now and then more).
fn item(out: &mut Vec<u8>, tag: u8, value: u32, r: &mut Rng) {
    let least = if value == 0 { r.below(2) } else if value < 0x100 { 1 } else if value < 0x1_0000 { 2 } else { 3 };
    let size = if r.one_in(12) { (least + 1).min(3) } else { least };
    out.push(tag | size as u8);
    out.extend_from_slice(&value.to_le_bytes()[..[0, 1, 2, 4][size]]);
}

/// The usages of an item of `count` values: single ones, a range, a delimited set, or ones with their own page.
fn usages(r: &mut Rng, out: &mut Vec<u8>, count: u32, wild: bool) {
    match r.below(8) {
        0 => {}
        1..=3 => {
            let first = r.below(0x40) as u32;
            let last = if wild && r.one_in(4) { r.edgy(16) as u32 } else { first + count.clamp(1, 0x400) - 1 };
            item(out, 0x18, first, r);
            item(out, 0x28, last, r);
        }
        4 => {
            item(out, 0xA8, 1, r);
            for _ in 0..1 + r.below(3) {
                item(out, 0x08, 0x30 + r.below(10) as u32, r);
            }
            if !(wild && r.one_in(4)) {
                item(out, 0xA8, 0, r);
            }
        }
        5 => {
            for _ in 0..1 + r.below(6) {
                out.push(0x0B);
                out.extend_from_slice(&((1 + r.below(3) as u32) << 16 | r.below(0x100) as u32).to_le_bytes());
            }
        }
        _ => {
            for _ in 0..count.min(1 + r.below(8) as u32) {
                item(out, 0x08, 0x30 + r.below(10) as u32, r);
            }
        }
    }
}

/// A descriptor: collections with fields of every kind, IDs in half of
/// them. One in three is wild: odd sizes, counts, IDs, pops and items here
/// and there.
fn gen_hid(r: &mut Rng) -> Vec<u8> {
    let wild = r.one_in(3);
    let ids = r.one_in(2);
    let mut d = Vec::new();
    let (mut open, mut pushed) = (0, 0);
    for _ in 0..1 + r.size(60) {
        if open == 0 {
            item(&mut d, 0x04, 1, r);
            item(&mut d, 0x08, 2 + r.below(6) as u32, r);
            item(&mut d, 0xA0, 1, r);
            open = 1;
            if ids {
                item(&mut d, 0x84, 1 + r.below(6) as u32, r);
            }
        }
        match r.below(16) {
            0 => {
                item(&mut d, 0x08, 1, r);
                item(&mut d, 0xA0, r.below(7) as u32, r);
                open += 1;
            }
            1 => {
                d.push(0xC0);
                open -= 1;
            }
            2 if ids => item(&mut d, 0x84, 1 + r.below(6) as u32, r),
            3 => {
                d.push(0xA4);
                pushed += 1;
            }
            4 if pushed > 0 => {
                d.push(0xB4);
                pushed -= 1;
            }
            5 if wild => match r.below(6) {
                0 => d.push(0xB4),
                1 => d.push(0xC0),
                2 => item(&mut d, 0x84, r.edgy(9) as u32, r),
                3 => {
                    let n = r.below(20);
                    d.extend_from_slice(&[0xFE, n as u8, r.byte()]);
                    d.extend(r.bytes(n));
                }
                4 => {
                    // A page of usages in an array.
                    d.extend_from_slice(&[0x1A, 0, 0, 0x2A, 0xFF, 0xFF, 0x81, 0]);
                }
                _ => {
                    let n = 1 + r.below(4);
                    d.extend(r.bytes(n));
                }
            },
            _ => {
                // Globals, some left as they were, then usages and the main item.
                if r.one_in(2) {
                    item(&mut d, 0x04, *r.pick(&[1, 2, 7, 8, 9, 0x0C, 0xFF00]), r);
                }
                let size = if wild && r.one_in(6) { r.edgy(32) as u32 } else { *r.pick(&[1, 1, 4, 8, 8, 10, 12, 16, 32, 3, 64]) };
                let count = if wild && r.one_in(6) { r.edgy(16) as u32 } else { r.below(17) as u32 };
                if r.one_in(2) {
                    let bits = 1 + r.below(16) as u32;
                    if r.one_in(3) {
                        d.push(0x16);
                        d.extend_from_slice(&((-1i32 << (bits - 1)) as i16).to_le_bytes());
                    } else {
                        item(&mut d, 0x14, r.below(2) as u32, r);
                    }
                    item(&mut d, 0x24, (1 << bits) - 1, r);
                }
                if r.one_in(6) {
                    item(&mut d, 0x34, 0, r);
                    item(&mut d, 0x44, r.edgy(16) as u32, r);
                    item(&mut d, 0x54, r.edgy(4) as u32, r);
                    item(&mut d, 0x64, r.edgy(16) as u32, r);
                }
                item(&mut d, 0x74, size, r);
                item(&mut d, 0x94, count, r);
                usages(r, &mut d, count, wild);
                item(&mut d, *r.pick(&[0x80, 0x80, 0x80, 0x90, 0xB0]), *r.pick(&[2, 2, 2, 0, 1, 3, 6, 0x42, 0x102]), r);
            }
        }
    }
    if !r.one_in(8) {
        d.extend(std::iter::repeat_n(0xC0, open));
    }
    d.truncate(MAX_DESCRIPTOR);
    d
}

/// Bit `k` of value `i`: its byte in a report, and its place there.
fn place(f: &Field, i: u16, k: usize) -> (usize, usize) {
    let at = f.bit as usize + usize::from(i) * usize::from(f.bits) + if f.id != 0 { 8 } else { 0 } + k;
    (at / 8, at % 8)
}

/// `get`, bit by bit.
fn slow_get(f: &Field, report: &[u8], i: u16) -> i32 {
    let mut v = 0i64;
    for k in 0..usize::from(f.bits) {
        let (byte, bit) = place(f, i, k);
        let on = i64::from(report[byte] >> bit & 1);
        v += if k + 1 == usize::from(f.bits) && f.logical.0 < 0 { -(on << k) } else { on << k };
    }
    v as i32
}

/// What holds of every descriptor accepted. `r` picks the fields and values tried.
fn check(d: &Descriptor, r: &mut Rng) {
    assert!(d.collections.len() <= MAX_COLLECTIONS && d.fields.len() <= MAX_FIELDS, "more than the limits");
    assert!(d.fields.iter().map(|f| f.usages.len()).sum::<usize>() <= MAX_USAGES, "more usages than the limit");
    assert!(d.collections.iter().enumerate().all(|(i, c)| c.parent.is_none_or(|p| usize::from(p) < i)), "a parent after its child");
    assert!(d.fields.iter().all(|f| f.id == 0) || d.fields.iter().all(|f| f.id != 0), "IDs on some fields only");
    let mut ends = vec![0u32; 3 * 256];
    for f in &d.fields {
        let end = &mut ends[f.kind as usize * 256 + usize::from(f.id)];
        assert!((1..=32).contains(&f.bits) && f.count != 0 && f.flags <= 0x1FF && usize::from(f.collection) < d.collections.len(), "{f:?}");
        assert!(f.flags & VARIABLE == 0 || f.usages.len() <= usize::from(f.count), "more usages than values");
        assert_eq!(f.bit, *end, "a gap or an overlap");
        *end += u32::from(f.bits) * u32::from(f.count);
        assert!(*end <= MAX_REPORT_BITS, "a report beyond the limit");
    }
    for _ in 0..d.fields.len().min(16) {
        let f = r.pick(&d.fields);
        let bytes = d.report_bytes(f.kind, f.id);
        assert_eq!(bytes, ends[f.kind as usize * 256 + usize::from(f.id)].div_ceil(8) as usize + usize::from(f.id != 0));
        let mut report = r.bytes(bytes);
        if f.id != 0 {
            report[0] = f.id;
        }
        assert!(f.get(&report, f.count).is_none() && f.usage(f.count).is_none(), "a value past the last");
        for i in [0, r.below(usize::from(f.count)) as u16, f.count - 1] {
            let old = slow_get(f, &report, i);
            assert_eq!(f.get(&report, i), Some(old));
            // Another value of its size; then the old one back, which leaves the report as it was.
            let unused = 32 - u32::from(f.bits);
            let raw = r.u32() << unused;
            let new = if f.logical.0 < 0 { raw as i32 >> unused } else { (raw >> unused) as i32 };
            let before = report.clone();
            assert!(f.set(&mut report, i, new), "{new} refused by {f:?}");
            assert_eq!(slow_get(f, &report, i), new);
            assert_eq!(f.get(&report, i), Some(new));
            assert!(f.set(&mut report, i, old) && report == before, "bits of other values changed");
            let _ = f.array_usage(old);
        }
        // One byte short: the last value is refused if it reaches there, never read beyond.
        let (last, _) = place(f, f.count - 1, usize::from(f.bits) - 1);
        assert_eq!(f.get(&report[..bytes - 1], f.count - 1).is_some(), last < bytes - 1);
    }
}

/// Reports read as a gamepad's, by a pad in the table or an unknown one;
/// whether the descriptor is a gamepad's.
fn play(d: &Descriptor, r: &mut Rng) -> bool {
    let (vendor, product) = *r.pick(&[(0, 0), (0x0079, 0x0006), (0x054C, 0x05C4), (0x054C, 0x0CE6)]);
    let Some(pad) = Pad::new(vendor, product, d) else { return false };
    for _ in 0..8 {
        let mut report = r.bytes(pad.report_bytes());
        if let Some(f) = d.fields.first().filter(|f| f.id != 0) {
            report[0] = f.id;
        }
        let _ = pad.read(&report);
        assert!(pad.read(&[]).is_none(), "controls in no bytes");
    }
    let mut out = [0; MAX_OUTPUT];
    let n = pad.rumble(r.u32() as u16, r.u32() as u16, &mut out);
    assert!(n.is_some() == pad.can_rumble() && n.is_none_or(|n| n <= out.len()), "motors {n:?}");
    true
}

impl Target for Hid {
    fn name(&self) -> &'static str {
        "hid"
    }

    fn generate(&mut self, r: &mut Rng) -> Vec<u8> {
        gen_hid(r)
    }

    fn run(&mut self, input: &[u8]) -> Vec<u64> {
        let d = match parse(input) {
            Ok(d) => d,
            Err(e) => return features(&[variant(&format!("{e:?}"))]),
        };
        // The values tried follow from the input, so a saved one replays.
        let seed = input.iter().fold(input.len() as u64, |h, &b| sig(&[h, u64::from(b)]));
        let mut r = Rng::new(seed);
        check(&d, &mut r);
        let gamepad = u64::from(play(&d, &mut r));
        let depth = d.collections.iter().filter(|c| c.parent.is_some()).count();
        let widest = d.fields.iter().map(|f| usize::from(f.bits)).max().unwrap_or(0);
        let ids: std::collections::HashSet<u8> = d.fields.iter().map(|f| f.id).collect();
        let usages = d.fields.iter().map(|f| f.usages.len()).sum();
        features(&[1 + gamepad, bucket(d.fields.len()), bucket(depth), bucket(widest), bucket(ids.len()), bucket(usages)])
    }

    fn max_input(&self) -> usize {
        MAX_DESCRIPTOR
    }

    fn memory(&self) -> Memory {
        // The fields and usages at their limits, and the reports tried.
        Memory::PerInput(2 << 20)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_generator_mostly_makes_what_the_parser_takes() {
        let mut r = Rng::new(11);
        let ok = (0..2000).filter(|_| parse(&gen_hid(&mut r)).is_ok()).count();
        assert!((1000..1950).contains(&ok), "{ok} of 2000 taken");
    }
}
