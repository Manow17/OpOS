//! The Calculator's keys, as sequences typed on the keyboard.

use crate::calc::{Calc, Key, MAX_TYPED, group, key_for_char};
use crate::decimal::Error;

/// Presses the keys of `s`: characters as typed (see `key_for_char`),
/// and `~` for ±, `E` for CE, `C` for C, `<` for ⌫.
fn run(c: &mut Calc, s: &str) {
    for ch in s.chars() {
        let k = match ch {
            '~' => Key::Negate,
            'E' => Key::ClearEntry,
            'C' => Key::Clear,
            '<' => Key::Back,
            ch => key_for_char(ch).unwrap_or_else(|| panic!("no key for {ch:?}")),
        };
        c.press(k);
    }
}

/// The display after the keys of `s`, from a new Calculator.
fn shows(s: &str) -> std::string::String {
    let mut c = Calc::new();
    run(&mut c, s);
    c.display()
}

fn both(s: &str) -> (std::string::String, std::string::String) {
    let mut c = Calc::new();
    run(&mut c, s);
    (c.display(), std::string::String::from(c.expression()))
}

#[test]
fn decimals_add_up() {
    assert_eq!(both("0.1+0.2="), ("0.3".into(), "0.1 + 0.2 =".into()));
    assert_eq!(shows("0.1+0.2*3="), "0.9");
    assert_eq!(shows("1.1*1.1="), "1.21");
    assert_eq!(shows("0.3-0.1="), "0.2");
    assert_eq!(shows("1/3*3="), "1");
    // Inside, 1 ÷ 3 × 3 is 32 nines: taking 1 away shows that.
    assert_eq!(shows("1/3*3=-1="), "-1e-32");
}

#[test]
fn operators_work_left_to_right() {
    assert_eq!(both("2+3*4="), ("20".into(), "5 \u{d7} 4 =".into()));
    assert_eq!(both("2+3*"), ("5".into(), "5 \u{d7}".into()));
    // The last of operators pressed in a row counts.
    assert_eq!(shows("5+-*2="), "10");
    assert_eq!(both("12-5"), ("5".into(), "12 \u{2013}".into()));
    assert_eq!(shows("8/2/2="), "2");
}

#[test]
fn equals_repeats_and_takes_the_number_shown() {
    assert_eq!(shows("2+3=="), "8");
    assert_eq!(both("2+3==="), ("11".into(), "8 + 3 =".into()));
    assert_eq!(shows("5+="), "10");
    assert_eq!(shows("2*=="), "8");
    // A new number then = applies the last operation to it.
    assert_eq!(shows("2+3=7="), "10");
    assert_eq!(both("7="), ("7".into(), "7 =".into()));
    // An operator after = goes on from the result.
    assert_eq!(shows("2+3=*2="), "10");
}

#[test]
fn functions_work_on_the_number_shown() {
    assert_eq!(both("9@"), ("3".into(), "sqrt(9)".into()));
    assert_eq!(both("5+9@="), ("8".into(), "5 + sqrt(9) =".into()));
    assert_eq!(both("3qq"), ("81".into(), "sqr(sqr(3))".into()));
    assert_eq!(both("4r"), ("0.25".into(), "1/(4)".into()));
    assert_eq!(both("2@"), ("1.414213562373095".into(), "sqrt(2)".into()));
    assert_eq!(shows("2@q"), "2");
    assert_eq!(both("5=~"), ("-5".into(), "negate(5)".into()));
    assert_eq!(both("10+4@~"), ("-2".into(), "10 + negate(sqrt(4))".into()));
    // Typing after a function replaces its result.
    assert_eq!(both("9@7"), ("7".into(), "".into()));
    assert_eq!(both("1+9@7"), ("7".into(), "1 +".into()));
}

#[test]
fn percent() {
    assert_eq!(both("200+10%"), ("20".into(), "200 + 20".into()));
    assert_eq!(shows("200+10%="), "220");
    assert_eq!(shows("200-10%="), "180");
    assert_eq!(shows("50*10%="), "5");
    assert_eq!(shows("50/10%="), "500");
    assert_eq!(shows("50%"), "0.5");
}

#[test]
fn typing() {
    assert_eq!(shows("12345678901234567890"), "1,234,567,890,123,456");
    assert_eq!(shows("0.12345678901234567"), "0.1234567890123456");
    assert_eq!(shows("0000"), "0");
    assert_eq!(shows("0.000"), "0.000");
    assert_eq!(shows("1.2.3"), "1.23");
    assert_eq!(shows("."), "0.");
    assert_eq!(shows("5~"), "-5");
    assert_eq!(shows("5~~"), "5");
    assert_eq!(shows("0~"), "0");
    assert_eq!(shows("1234567"), "1,234,567");
    assert_eq!(shows("-"), "0");
    assert_eq!(MAX_TYPED, 16);
}

#[test]
fn clearing_and_taking_back() {
    assert_eq!(shows("123<<"), "1");
    assert_eq!(shows("1<"), "0");
    assert_eq!(shows("5~<"), "0");
    assert_eq!(shows("1.5<<"), "1");
    // ⌫ does not touch a result; it clears the expression line.
    assert_eq!(both("2+3=<"), ("5".into(), "".into()));
    assert_eq!(shows("5+3E2="), "7");
    assert_eq!(shows("5+E="), "5");
    assert_eq!(both("5+3C"), ("0".into(), "".into()));
    assert_eq!(shows("5+3C2="), "2");
}

#[test]
fn errors_and_starting_again() {
    assert_eq!(both("1/0="), ("Cannot divide by zero".into(), "1 \u{f7} 0 =".into()));
    assert_eq!(shows("0/0="), "Result is undefined");
    assert_eq!(shows("2~@"), "Invalid input");
    assert_eq!(shows("0r"), "Cannot divide by zero");
    // Only a digit, the point, C, CE and ⌫ go on after an error.
    assert_eq!(shows("1/0=+"), "Cannot divide by zero");
    assert_eq!(shows("1/0=5"), "5");
    assert_eq!(shows("1/0=."), "0.");
    assert_eq!(both("1/0=E"), ("0".into(), "".into()));
    assert_eq!(shows("1/0=<"), "0");
    assert_eq!(shows("1/0=3+4="), "7");
    // Dividing by zero in a chain.
    assert_eq!(both("6/0+"), ("Cannot divide by zero".into(), "6 \u{f7} 0 =".into()));
    let mut c = Calc::new();
    run(&mut c, "1/0=");
    assert_eq!(c.error(), Some(Error::DivideByZero));
    assert_eq!(c.copy_text(), None);
}

#[test]
fn the_range() {
    let mut c = Calc::new();
    assert!(c.paste("9e9999"));
    run(&mut c, "*10=");
    assert_eq!(c.display(), "Overflow");
    let mut c = Calc::new();
    assert!(c.paste("1e-9999"));
    run(&mut c, "/10=");
    assert_eq!(c.display(), "0");
    assert_eq!(shows("9999999999999999*9999999999999999="), "9.999999999999998e+31");
    assert_eq!(shows("1000000*1000="), "1,000,000,000");
}

#[test]
fn copy_and_paste() {
    let mut c = Calc::new();
    run(&mut c, "1234.5");
    assert_eq!(c.copy_text().as_deref(), Some("1234.5"));
    run(&mut c, "C12.");
    assert_eq!(c.copy_text().as_deref(), Some("12"));
    run(&mut c, "C2/3=");
    assert_eq!(c.copy_text().as_deref(), Some("0.6666666666666667"));
    assert_eq!(c.display(), "0.6666666666666667");
    // Paste: a number becomes the next operand.
    let mut c = Calc::new();
    assert!(c.paste("1,234.5"));
    assert_eq!(c.display(), "1,234.5");
    run(&mut c, "+");
    assert!(c.paste(" 0.5\r\n"));
    assert_eq!(c.expression(), "1,234.5 +");
    run(&mut c, "=");
    assert_eq!(c.display(), "1,235");
    // Something else changes nothing.
    assert!(!c.paste("twelve"));
    assert!(!c.paste(""));
    assert_eq!(c.display(), "1,235");
    // Pasting after an error starts again.
    run(&mut c, "/0=");
    assert!(c.paste("4"));
    run(&mut c, "*2=");
    assert_eq!(c.display(), "8");
    // Digits after a paste start a new number.
    let mut c = Calc::new();
    assert!(c.paste("12"));
    run(&mut c, "3");
    assert_eq!(c.display(), "3");
}

#[test]
fn keys_from_characters() {
    assert_eq!(key_for_char('7'), Some(Key::Digit(7)));
    assert_eq!(key_for_char(','), Some(Key::Point));
    assert_eq!(key_for_char('\r'), Some(Key::Equals));
    assert_eq!(key_for_char('\u{1b}'), Some(Key::Clear));
    assert_eq!(key_for_char('\u{8}'), Some(Key::Back));
    assert_eq!(key_for_char('X'), key_for_char('*'));
    assert_eq!(key_for_char('a'), None);
    assert_eq!(key_for_char(' '), None);
}

#[test]
fn grouping() {
    assert_eq!(group("0"), "0");
    assert_eq!(group("123"), "123");
    assert_eq!(group("1234"), "1,234");
    assert_eq!(group("-123456.789"), "-123,456.789");
    assert_eq!(group("1.5e+20"), "1.5e+20");
    assert_eq!(group("1234."), "1,234.");
}
