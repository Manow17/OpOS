//! What an instruction gives one lane, from its sources' values. Denormal
//! sources are zero already where the manual makes them so.

use super::legal::{function, test};
use super::num::{Value, fused, is_float, size};
use Value::{Float, Int};
use opos_gputypes::Error;
use opos_gputypes::shader::{Type, Un};
use opos_shader::arith::unary;
use opos_xe_isa::{Num, Opcode};

/// What a division by zero gives: the manual does not say, so nobody may rely on it.
pub const NOBODY_KNOWS: i128 = 0x5bad_c0de;

/// A result, and what goes where else.
pub struct Given {
    pub value: Value,
    pub second: Option<i128>, // the accumulator's, or a division's remainder
}

fn floats(v: &[Value; 3]) -> [f64; 3] {
    v.map(|v| match v { Float(x) => x, Int(i) => i as f64 })
}

fn ints(v: &[Value; 3]) -> [i128; 3] {
    v.map(|v| match v { Int(i) => i, Float(_) => 0 })
}

/// `src`: the sources' types; `kept`: the accumulator, where the instruction reads it.
pub fn compute(op: Opcode, func: u8, src: &[Num], v: &[Value; 3], kept: Value) -> Result<Given, Error> {
    let value = if is_float(src[0]) {
        Float(of_floats(op, func, floats(v), if let Float(x) = kept { x } else { 0.0 })?)
    } else {
        let (value, second) = of_ints(op, func, src, ints(v), if let Int(i) = kept { i } else { 0 })?;
        return Ok(Given { value: Int(value), second });
    };
    Ok(Given { value, second: None })
}

/// Of 32 bits, rounded as the shaders' reference does; what 16 bits hold passes through whole.
fn single(op: Un, x: f64) -> f64 {
    f64::from(f32::from_bits(unary(op, Type::F32, u64::from((x as f32).to_bits())) as u32))
}

fn of_floats(op: Opcode, func: u8, [a, b, c]: [f64; 3], kept: f64) -> Result<f64, Error> {
    use Opcode::*;
    Ok(match op {
        Mov => a,
        Add => a + b,
        Mul => a * b,
        Mac => fused(a, b, kept),
        Mad => fused(b, c, a),
        // Just below a whole number this rounds to 1, which the manual allows ("[0.0, 1.0]").
        Frc => a - single(Un::Floor, a),
        Rndd => single(Un::Floor, a),
        Rndu => single(Un::Ceil, a),
        Rnde => single(Un::RoundEven, a),
        Rndz => single(Un::Trunc, a),
        Math => match func {
            function::INVERSE => single(Un::Rcp, a),
            // Base 2 for the logarithm by volume 9 (pages 452 and 513), against volume 2b's
            // "natural". For the power volume 2b says "E^src0" and nothing says 2^x: that base
            // only follows from the logarithm's. Neither is measured.
            function::LOG => single(Un::Log2, a),
            function::EXP => single(Un::Exp2, a),
            function::ROOT => single(Un::Sqrt, a),
            function::INVERSE_ROOT => single(Un::Rsqrt, a),
            function::SIN => single(Un::Sin, a),
            function::COS => single(Un::Cos, a),
            _ => return Err(Error::Unsupported),
        },
        _ => return Err(Error::Unsupported),
    })
}

fn of_ints(op: Opcode, func: u8, src: &[Num], [a, b, c]: [i128; 3], kept: i128) -> Result<(i128, Option<i128>), Error> {
    use Opcode::*;
    let (x, y) = (a as u32, b as u32);
    let first = |found: u32| if found == 32 { u32::MAX.into() } else { found.into() };
    Ok((
        match op {
            Mov => a,
            Add => a + b,
            Mul => a * b,
            Avg => (a + b + 1) >> 1,
            Mac => a * b + kept,
            Mad => a + b * c,
            Not => a, // the source is inverted by who reads it
            And => a & b,
            Or => a | b,
            Xor => a ^ b,
            Shl => a << (b & 31),
            Shr | Asr => a >> (b & 31),
            Rol | Ror => {
                let (width, mask) = (8 * size(src[0]) as i128, (1i128 << (8 * size(src[0]))) - 1);
                let by = b & (width - 1);
                let left = if op == Rol { by } else { (width - by) & (width - 1) };
                (a << left | a >> (width - left)) & mask
            }
            Bfrev => x.reverse_bits().into(),
            Lzd => x.leading_zeros().into(),
            Fbl => first(x.trailing_zeros()),
            Fbh if src[0] == Num::D => first((if a < 0 { !x } else { x }).leading_zeros()),
            Fbh => first(x.leading_zeros()),
            Cbit => (a as u64).count_ones().into(),
            Bfe => {
                let (width, offset) = (x & 31, y & 31);
                let field = i128::from(c as u32) >> offset & ((1 << width) - 1);
                let signed = src[2] == Num::D && width > 0 && offset + width <= 32 && field >> (width - 1) & 1 == 1;
                if width == 0 {
                    0
                } else if offset + width > 32 {
                    c >> offset
                } else if signed {
                    field - (1 << width)
                } else {
                    field
                }
            }
            Bfi1 => i128::from((((1u64 << (x & 31)) - 1) << (y & 31)) as u32),
            Bfi2 => i128::from(y.wrapping_shl(x.trailing_zeros()) & x | c as u32 & !x),
            Addc => return Ok((i128::from(x.wrapping_add(y)), Some(i128::from(x.checked_add(y).is_none())))),
            Subb => return Ok((i128::from(x.wrapping_sub(y)), Some(i128::from(x < y)))),
            Mach => {
                let whole = ((b >> 16) * a << 16) + kept;
                return Ok((whole >> 32, Some(whole)));
            }
            Math => {
                let (quotient, remainder) = if b == 0 { (NOBODY_KNOWS, NOBODY_KNOWS) } else { (a / b, a % b) };
                return match func {
                    function::DIVIDE => Ok((quotient, Some(remainder))),
                    function::QUOTIENT => Ok((quotient, None)),
                    function::REMAINDER => Ok((remainder, None)),
                    _ => Err(Error::Unsupported),
                };
            }
            _ => return Err(Error::Unsupported),
        },
        None,
    ))
}

/// Whether `a` stands to `b` as the test asks. NaN is unequal to all, and nothing else.
pub fn compare(how: u8, a: Value, b: Value) -> Result<bool, Error> {
    fn of<T: PartialOrd>(how: u8, a: T, b: T) -> Result<bool, Error> {
        Ok(match how {
            test::ZERO => a == b,
            test::NOT_ZERO => a != b,
            test::GREATER => a > b,
            test::GREATER_EQUAL => a >= b,
            test::LESS => a < b,
            test::LESS_EQUAL => a <= b,
            _ => return Err(Error::Invalid("no such test")),
        })
    }
    match (a, b) {
        (Int(a), Int(b)) => of(how, a, b),
        _ => {
            let [a, b, _] = floats(&[a, b, Int(0)]);
            match how {
                test::UNORDERED => Ok(a.is_nan() || b.is_nan()),
                _ => of(how, a, b),
            }
        }
    }
}

/// As `sel` chooses its first source by a test.
pub fn chooses(how: u8, a: Value, b: Value) -> Result<bool, Error> {
    match how {
        test::LESS | test::GREATER_EQUAL => compare_numbers(how, a, b),
        _ => Ok(compare(how, a, b)? && !compare(test::UNORDERED, a, b).unwrap_or(false)),
    }
}

/// As [`compare`], but where one side alone is NaN the other wins, and -0 is
/// less than +0 (9:442): for the smaller and the larger of two.
pub fn compare_numbers(how: u8, a: Value, b: Value) -> Result<bool, Error> {
    let nan = |v: Value| matches!(v, Float(x) if x.is_nan());
    let zero = |v: Value| matches!(v, Float(0.0));
    let negative = |v: Value| matches!(v, Float(x) if x.is_sign_negative());
    match how {
        test::LESS | test::GREATER_EQUAL if nan(b) => Ok(true),
        test::LESS | test::GREATER_EQUAL if nan(a) => Ok(false),
        test::LESS | test::GREATER_EQUAL if zero(a) && zero(b) => {
            let less = negative(a) && !negative(b);
            Ok(less == (how == test::LESS))
        }
        test::LESS | test::GREATER_EQUAL => compare(how, a, b),
        _ => Err(Error::Invalid("this comparison knows less and not less alone")),
    }
}
