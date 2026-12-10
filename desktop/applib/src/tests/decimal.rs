//! The decimal arithmetic against references computed another way:
//! integer arithmetic for exact sums and products, schoolbook long
//! division digit by digit for quotients, known roots.

use crate::decimal::{DISPLAY_DIGITS, Dec, Error, PRECISION};
use std::format;
use std::string::{String, ToString};
use std::vec::Vec;

fn d(s: &str) -> Dec {
    Dec::parse(s).unwrap_or_else(|| panic!("{s:?} is a number"))
}

/// A small generator of test numbers (xorshift).
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

#[test]
fn the_classic_surprises_are_exact() {
    assert_eq!(d("0.1").add(d("0.2")), Ok(d("0.3")));
    assert_eq!(d("0.3").sub(d("0.1")), Ok(d("0.2")));
    assert_eq!(d("1.1").mul(d("1.1")), Ok(d("1.21")));
    assert_eq!(d("0.1").mul(d("3")), Ok(d("0.3")));
    assert_eq!(d("1").div(d("10")), Ok(d("0.1")));
    assert_eq!(d("4.35").mul(d("100")), Ok(d("435")));
    assert_eq!(d("1.005").mul(d("1000")), Ok(d("1005")));
    // Equal values are equal, whatever their digits.
    assert_eq!(d("1.50"), d("1.5"));
    assert_eq!(d("-0"), Dec::ZERO);
    assert_eq!(d("2").sub(d("2")), Ok(Dec::ZERO));
    assert!(!d("2").sub(d("2")).unwrap().is_negative());
}

#[test]
fn parse_reads_numbers_and_refuses_the_rest() {
    assert_eq!(d("1,234.5").full(), "1234.5");
    assert_eq!(d(" -12 ").full(), "-12");
    assert_eq!(d("+.5").full(), "0.5");
    assert_eq!(d("5.").full(), "5");
    assert_eq!(d("1e3").full(), "1000");
    assert_eq!(d("1.5E-3").full(), "0.0015");
    assert_eq!(d("000123.4500").full(), "123.45");
    for bad in ["", ".", "-", "1.2.3", "abc", "1e", "1e+", "12a", "1e1234567", "--1", "0x10"] {
        assert_eq!(Dec::parse(bad), None, "{bad:?}");
    }
    // More than 32 digits are rounded, halves away from zero.
    assert_eq!(d("1.23456789012345678901234567890125").full(), "1.2345678901234567890123456789013");
    assert_eq!(d("-1.23456789012345678901234567890125").full(), "-1.2345678901234567890123456789013");
    assert_eq!(d("1.234567890123456789012345678901249999").full(), "1.2345678901234567890123456789012");
    assert_eq!(d("99999999999999999999999999999999.5").text(16), "1e+32");
    // 80 digits: those past 70 cannot change the rounding.
    let long = format!("0.{}", "6".repeat(80));
    assert_eq!(d(&long).full(), format!("0.{}7", "6".repeat(31)));
}

#[test]
fn sums_and_differences_are_exact_when_they_fit() {
    // a = ca × 10^ea, b = cb × 10^eb with 16-digit coefficients and
    // exponents from -7 to 7: the exact sum fits in 31 digits. The
    // reference is the integer (a + b) × 10^7.
    let mut r = Rng(0x1234_5678_9ABC_DEF1);
    for _ in 0..20_000 {
        let num = |r: &mut Rng| {
            let c = r.below(10_000_000_000_000_000) as i128;
            let e = r.below(15) as i32 - 7;
            let neg = r.below(2) == 1;
            let scaled = c * 10i128.pow((e + 7) as u32) * if neg { -1 } else { 1 };
            (Dec::parse(&format!("{}{c}e{e}", if neg { "-" } else { "" })).unwrap(), scaled)
        };
        let (a, sa) = num(&mut r);
        let (b, sb) = num(&mut r);
        assert_eq!(a.add(b), Ok(d(&format!("{}e-7", sa + sb))), "{} + {}", a.full(), b.full());
        assert_eq!(a.sub(b), Ok(d(&format!("{}e-7", sa - sb))), "{} - {}", a.full(), b.full());
    }
}

#[test]
fn products_of_typed_numbers_are_exact() {
    let mut r = Rng(0x0F0F_1234_5555_9999);
    for _ in 0..20_000 {
        let a = r.below(10_000_000_000_000_000) as u128;
        let b = r.below(10_000_000_000_000_000) as u128;
        let (ea, eb) = (r.below(41) as i32 - 20, r.below(41) as i32 - 20);
        let got = d(&format!("{a}e{ea}")).mul(d(&format!("-{b}e{eb}")));
        assert_eq!(got, Ok(d(&format!("-{}e{}", a * b, ea + eb))), "{a}e{ea} × {b}e{eb}");
    }
    let nines = d("9999999999999999");
    assert_eq!(nines.mul(nines).unwrap().full(), "99999999999999980000000000000001");
}

#[test]
fn long_products_round_to_32_digits() {
    // 32 nines squared, 99...98 00...01 (64 digits), keeps its first 32.
    let a = d(&"9".repeat(32));
    let p = a.mul(a).unwrap();
    assert_eq!(p.full(), format!("9.{}8e+63", "9".repeat(30)));
    // An exact half rounds away from zero: 5 × 10^-32 more than 1.
    let x = format!("1.{}5", "0".repeat(31));
    let want = format!("1.{}1", "0".repeat(30));
    assert_eq!(d(&x).full(), want);
    assert_eq!(d(&format!("-{x}")).full(), format!("-{want}"));
}

/// `a ÷ b` (both positive integers) to `PRECISION` significant digits,
/// halves away from zero, by long division: the digits and the power of
/// ten of the first.
fn long_division(a: u64, b: u64) -> (Vec<u8>, i32) {
    let mut digits = Vec::new();
    let int = a / b;
    let mut rem = a % b;
    let int_digits: Vec<u8> = if int == 0 { Vec::new() } else { int.to_string().bytes().map(|c| c - b'0').collect() };
    let mut lead = int_digits.len() as i32 - 1;
    digits.extend(int_digits);
    let mut leading = digits.is_empty();
    while digits.len() < PRECISION as usize + 1 {
        rem *= 10;
        let q = (rem / b) as u8;
        rem %= b;
        if leading && q == 0 {
            lead -= 1;
            continue;
        }
        leading = false;
        digits.push(q);
    }
    let up = digits[PRECISION as usize] >= 5;
    digits.truncate(PRECISION as usize);
    if up {
        let mut i = digits.len();
        loop {
            i -= 1;
            if digits[i] == 9 {
                digits[i] = 0;
                if i == 0 {
                    digits.insert(0, 1);
                    digits.truncate(PRECISION as usize);
                    lead += 1;
                    break;
                }
            } else {
                digits[i] += 1;
                break;
            }
        }
    }
    while digits.last() == Some(&0) {
        digits.pop();
    }
    (digits.into_iter().map(|x| x + b'0').collect(), lead)
}

#[test]
fn quotients_round_once_to_32_digits() {
    assert_eq!(d("1").div(d("3")).unwrap().full(), "0.33333333333333333333333333333333");
    assert_eq!(d("2").div(d("3")).unwrap().full(), "0.66666666666666666666666666666667");
    assert_eq!(d("1").div(d("7")).unwrap().full(), "0.14285714285714285714285714285714");
    assert_eq!(d("-10").div(d("4")).unwrap().full(), "-2.5");
    assert_eq!(d("1").div(d("8")).unwrap().full(), "0.125");
    let mut r = Rng(0xDEAD_BEEF_0BAD_F00D);
    for i in 0..20_000 {
        let (a, b) = if i < 1000 { (1 + i / 37, 1 + i % 37) } else { (1 + r.below(1_000_000_000), 1 + r.below(1_000_000_000)) };
        let (want, lead) = long_division(a, b);
        let q = d(&a.to_string()).div(d(&b.to_string())).unwrap();
        let (neg, got, got_lead) = q.rounded(PRECISION);
        assert!(!neg);
        assert_eq!((String::from_utf8(got).unwrap(), got_lead), (String::from_utf8(want).unwrap(), lead), "{a} / {b}");
    }
}

#[test]
fn division_by_zero_and_its_kinds() {
    assert_eq!(d("5").div(Dec::ZERO), Err(Error::DivideByZero));
    assert_eq!(Dec::ZERO.div(Dec::ZERO), Err(Error::Undefined));
    assert_eq!(Dec::ZERO.div(d("5")), Ok(Dec::ZERO));
}

#[test]
fn square_roots() {
    // Known roots to more than 32 digits, rounded by hand.
    assert_eq!(d("2").sqrt().unwrap().full(), "1.4142135623730950488016887242097");
    assert_eq!(d("3").sqrt().unwrap().full(), "1.7320508075688772935274463415059");
    assert_eq!(d("10").sqrt().unwrap().full(), "3.1622776601683793319988935444327");
    assert_eq!(d("0.1").sqrt().unwrap().full(), "0.31622776601683793319988935444327");
    // Exact roots are exact.
    for (x, r) in [("16", "4"), ("0.25", "0.5"), ("1e-20", "0.0000000001"), ("1.44", "1.2"), ("12345678987654321", "111111111"), ("1", "1")] {
        assert_eq!(d(x).sqrt().unwrap(), d(r), "sqrt({x})");
    }
    assert_eq!(Dec::ZERO.sqrt(), Ok(Dec::ZERO));
    assert_eq!(d("-4").sqrt(), Err(Error::Invalid));
    // The square of a root is the number within the last digits.
    let mut r = Rng(0x5151_5151_1234_4321);
    for _ in 0..3000 {
        let x = d(&format!("{}e{}", 1 + r.below(10_000_000_000_000_000), r.below(81) as i32 - 40));
        let s = x.sqrt().unwrap();
        let diff = s.mul(s).unwrap().sub(x).unwrap();
        if !diff.is_zero() {
            let (_, _, lead_d) = diff.rounded(4);
            let (_, _, lead_x) = x.rounded(4);
            assert!(lead_d <= lead_x - 30, "sqrt({}) = {}", x.full(), s.full());
        }
    }
}

#[test]
fn the_range_ends_at_ten_to_the_ten_thousand() {
    let big = d("9.9e9999");
    assert_eq!(big.mul(d("10")), Err(Error::Overflow));
    assert_eq!(big.add(big), Err(Error::Overflow));
    assert!(big.add(d("1e9999")).is_err());
    assert_eq!(d("1e-9999").div(d("10")), Ok(Dec::ZERO));
    assert_eq!(d("1e5000").mul(d("1e5000")), Err(Error::Overflow));
    assert_eq!(d("1").div(d("1e-9999")), Ok(d("1e9999")));
    assert_eq!(d("10").div(d("1e-9999")), Err(Error::Overflow));
    assert_eq!(Dec::parse("1e10000"), None);
    // Adding something far too small changes nothing; nor in the other
    // order.
    assert_eq!(d("1").add(d("1e-40")), Ok(d("1")));
    assert_eq!(d("1e-40").add(d("1")), Ok(d("1")));
    assert_eq!(d("1").sub(d("1e-40")), Ok(d("1")));
    assert_eq!(d("1").sub(d("1e-33")), Ok(d("1")));
    assert_eq!(d("1").sub(d("1e-32")).unwrap().full(), "0.99999999999999999999999999999999");
}

#[test]
fn the_display_shows_16_digits() {
    let show = |x: Dec| x.text(DISPLAY_DIGITS);
    assert_eq!(show(d("1").div(d("3")).unwrap()), "0.3333333333333333");
    assert_eq!(show(d("2").div(d("3")).unwrap()), "0.6666666666666667");
    assert_eq!(show(d("1").div(d("3")).unwrap().mul(d("3")).unwrap()), "1");
    assert_eq!(show(d("2").sqrt().unwrap()), "1.414213562373095");
    assert_eq!(show(d("2").sqrt().unwrap().mul(d("2").sqrt().unwrap()).unwrap()), "2");
    assert_eq!(show(d("9999999999999999")), "9999999999999999");
    assert_eq!(show(d("12345678901234567")), "1.234567890123457e+16");
    assert_eq!(show(d("1e16")), "1e+16");
    assert_eq!(show(d("-2.5")), "-2.5");
    assert_eq!(show(d("0.0000001")), "0.0000001");
    assert_eq!(show(d("0.0000000000000001")), "0.0000000000000001");
    assert_eq!(show(d("0.00000000000000012")), "1.2e-16");
    assert_eq!(show(d("1e-17")), "1e-17");
    assert_eq!(show(d("1").div(d("3")).unwrap().div(d("1000")).unwrap()), "3.333333333333333e-4");
    assert_eq!(show(d("123456789012345.67")), "123456789012345.7");
    assert_eq!(show(d("999999999999999.95")), "1000000000000000");
    assert_eq!(show(d("9999999999999999.5")), "1e+16");
    assert_eq!(show(Dec::ZERO), "0");
    assert_eq!(show(d("1e9999")), "1e+9999");
    assert_eq!(show(d("-1.5e-9999")), "-1.5e-9999");
    assert_eq!(show(Dec::from_int(-1234)), "-1234");
}
