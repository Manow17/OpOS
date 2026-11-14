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

text = "\n".join(out) + "\n"
dest = pathlib.Path(__file__).resolve().parent.parent / "win" / "rtl" / "src" / "math" / "tables.rs"
dest.write_text(text, newline="\n")
print("pi check", str(PI)[:40])
print("lines", len(out))
