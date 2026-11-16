"""Generates win/rtl/src/math/tables.rs: the constants and tables of the math
library to 106+ bits, computed with Python's decimal module at 500 digits.

A development tool; its output is committed. Run: python tools/gen_math_tables.py
"""
import pathlib
import struct
from decimal import Decimal as D, getcontext

getcontext().prec = 500


def bits(x: float) -> str:
    return "0x%016X" % struct.unpack("<Q", struct.pack("<d", x))[0]


def dd(v: D):
    hi = float(v)
    lo = float(v - D(hi))
    return hi, lo


def trunc_bits(v: D, nbits: int) -> float:
    """v rounded toward zero to `nbits` significant bits (as a double)."""
    f = float(v)
    m, e = __import__("math").frexp(f)
    scale = 2 ** nbits
    t = int(D(v) / D(2) ** (e - nbits))  # truncate
    return t * 2.0 ** (e - nbits)


def atan_series(x: D) -> D:
    # Reduce |x| below 0.1 by halving the angle: atan(x) = 2 atan(x / (1 + sqrt(1 + x^2))).
    k = 0
    while abs(x) > D("0.1"):
        x = x / (1 + (1 + x * x).sqrt())
        k += 1
    s, term, n, x2 = D(0), x, 1, x * x
    while True:
        t = term / n
        if abs(t) < D(10) ** -480:
            break
        s += t
        term *= -x2
        n += 2
    return s * (2 ** k)


PI = 16 * atan_series(D(1) / 5) - 4 * atan_series(D(1) / 239)
LN2 = D(2).ln()
LN10 = D(10).ln()

out = []
w = out.append
w("//! Generated: constants and tables of the math library, each the nearest")
w("//! double (and, for pairs, the nearest double of the remainder), from")
w("//! 500-digit values. Do not edit by hand.")
w("")
w("#![allow(clippy::unreadable_literal, clippy::excessive_precision)]")
w("")


def const(name, x, doc):
    w(f"/// {doc}")
    w(f"pub const {name}: f64 = f64::from_bits({bits(x)});")


def const_dd(name, v, doc):
    hi, lo = dd(v)
    w(f"/// {doc} (high and low parts).")
    w(f"pub const {name}: (f64, f64) = (f64::from_bits({bits(hi)}), f64::from_bits({bits(lo)}));")


# ---- exp ----
const("INV_LN2_64", float(64 / LN2), "64 / ln 2.")
l64 = LN2 / 64
l64_hi = trunc_bits(l64, 36)
const("LN2_64_HI", l64_hi, "ln 2 / 64 to 36 bits (n * this is exact for |n| < 2^17).")
const("LN2_64_LO", float(l64 - D(l64_hi)), "ln 2 / 64 minus LN2_64_HI.")
w("/// 2^(j/64), j = 0..63.")
w("pub const EXP2_64: [(f64, f64); 64] = [")
for j in range(64):
    v = (D(j) / 64 * LN2).exp()
    hi, lo = dd(v)
    w(f"    (f64::from_bits({bits(hi)}), f64::from_bits({bits(lo)})),")
w("];")

# ---- log ----
ln2_hi = trunc_bits(LN2, 42)
const("LN2_HI", ln2_hi, "ln 2 to 42 bits (k * this is exact for |k| < 2^11).")
const("LN2_LO", float(LN2 - D(ln2_hi)), "ln 2 minus LN2_HI.")
w("/// For m in [1 + j/128, 1 + (j+1)/128): an approximation of 1/m with 10")
w("/// significant bits, and -ln of it (high, low).")
w("pub const LOG_TABLE: [(f64, f64, f64); 128] = [")
for j in range(128):
    c = 1 + (D(j) + D("0.5")) / 128
    inv = 1 / c
    # Round 1/c to 10 significant bits.
    import math
    f = float(inv)
    m, e = math.frexp(f)
    q = round(inv / D(2) ** (e - 10))
    inv_c = q * 2.0 ** (e - 10)
    hi, lo = dd(-D(inv_c).ln())
    w(f"    (f64::from_bits({bits(inv_c)}), f64::from_bits({bits(hi)}), f64::from_bits({bits(lo)})),")
w("];")
const_dd("INV_LN10", 1 / LN10, "1 / ln 10")
const_dd("INV_LN2", 1 / LN2, "1 / ln 2")

# ---- sin, cos, tan ----
const("TWO_OVER_PI", float(2 / PI), "2 / pi.")
pio2 = PI / 2
p1 = trunc_bits(pio2, 32)
r = pio2 - D(p1)
p2 = trunc_bits(r, 32)
r -= D(p2)
p3 = trunc_bits(r, 32)
r -= D(p3)
p4 = float(r)
const("PIO2_1", p1, "pi/2, first 32 bits.")
const("PIO2_2", p2, "pi/2, next 32 bits.")
const("PIO2_3", p3, "pi/2, next 32 bits.")
const("PIO2_4", p4, "pi/2, the rest (rounded).")
const_dd("PIO2", pio2, "pi / 2")
const_dd("PIO4", PI / 4, "pi / 4")
const_dd("PI", PI, "pi")
# Bits of 2/pi after the binary point, 64 per word, most significant first.
v = 2 / PI
words = []
for _ in range(20):
    v *= D(2) ** 64
    i = int(v)
    words.append(i)
    v -= i
w("/// The bits of 2/pi after the binary point (2/pi = 0.101000101...b), 64")
w("/// per word, most significant first: 1280 bits.")
w("pub const TWO_OVER_PI_BITS: [u64; 20] = [")
for i in range(0, 20, 4):
    w("    " + " ".join("0x%016X," % x for x in words[i:i + 4]))
w("];")

# ---- atan ----
w("/// atan(k/16), k = 0..16.")
w("pub const ATAN_K16: [(f64, f64); 17] = [")
for k in range(17):
    hi, lo = dd(atan_series(D(k) / 16) if k else D(0))
    w(f"    (f64::from_bits({bits(hi)}), f64::from_bits({bits(lo)})),")
w("];")

# ---- erf, gamma ----
from fractions import Fraction


def bernoulli(n):
    """B_0..B_n as fractions (B_1 = +1/2), by the Akiyama-Tanigawa algorithm."""
    out_b = []
    a = [Fraction(0)] * (n + 1)
    for m in range(n + 1):
        a[m] = Fraction(1, m + 1)
        for j in range(m, 0, -1):
            a[j - 1] = j * (a[j - 1] - a[j])
        out_b.append(a[0])
    return out_b


B = bernoulli(80)


def frac(f: Fraction) -> D:
    return D(f.numerator) / D(f.denominator)


def zeta(s: int) -> D:
    """zeta(s) for an integer s >= 2, by Euler-Maclaurin summation."""
    n = 60
    total = sum(D(k) ** -s for k in range(1, n))
    total += D(n) ** (1 - s) / (s - 1) + D(n) ** -s / 2
    rising = D(s)  # s (s+1) ... (s+2j-2)
    fact = D(2)  # (2j)!
    for j in range(1, 40):
        total += frac(B[2 * j]) / fact * rising * D(n) ** (-s - 2 * j + 1)
        rising *= (s + 2 * j - 1) * (s + 2 * j)
        fact *= (2 * j + 1) * (2 * j + 2)
    return total


def euler_gamma() -> D:
    """Euler's constant by the Brent-McMillan formula: A/B - ln n."""
    n = 400
    a = b = D(0)
    term = D(1)  # (n^k / k!)^2
    h = D(0)
    for k in range(0, 4000):
        if k:
            term *= D(n * n) / (k * k)
            h += D(1) / k
        a += term * h
        b += term
        if k > 2 * n and term < D(10) ** -490:
            break
    return a / b - D(n).ln()


SQRT_PI = PI.sqrt()
EULER = euler_gamma()
const_dd("TWO_OVER_SQRT_PI", 2 / SQRT_PI, "2 / sqrt(pi)")
const_dd("INV_SQRT_PI", 1 / SQRT_PI, "1 / sqrt(pi)")
const_dd("HALF_LN_2PI", (2 * PI).ln() / 2, "ln(2 pi) / 2")
w("/// lgamma(2 + z) = sum of c_k z^k, k = 1..40: c_1 = 1 - Euler's constant,")
w("/// c_k = (-1)^k (zeta(k) - 1) / k.")
w("pub const LGAMMA2: [(f64, f64); 40] = [")
for k in range(1, 41):
    c = 1 - EULER if k == 1 else (-1) ** k * (zeta(k) - 1) / k
    hi, lo = dd(c)
    w(f"    (f64::from_bits({bits(hi)}), f64::from_bits({bits(lo)})),")
w("];")
w("/// Stirling's series: B_2k / (2k (2k - 1)), k = 1..20.")
w("pub const STIRLING: [(f64, f64); 20] = [")
for k in range(1, 21):
    hi, lo = dd(frac(B[2 * k]) / (2 * k * (2 * k - 1)))
    w(f"    (f64::from_bits({bits(hi)}), f64::from_bits({bits(lo)})),")
w("];")

text = "\n".join(out) + "\n"
dest = pathlib.Path(__file__).resolve().parent.parent / "win" / "rtl" / "src" / "math" / "tables.rs"
dest.write_text(text, newline="\n")
print("pi check", str(PI)[:40])
print("lines", len(out))
