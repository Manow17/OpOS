// stage cs
// models 5_0 5_1
// Fused multiply and add, choices, comparisons of doubles.
#include "world.hlsl"
RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

void put2(double2 d) { uint4 w; asuint(d.x, w.x, w.y); asuint(d.y, w.z, w.w); PUT(w) } // for a double2 at once fxc mixes the words up
[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256;
    double2 a = f[i].xy, b = f[15 - i].zw, c = double2(asdouble(0x12345678 * i, 0x3ff00000 + i), asdouble(0x9abcdef0 * i, 0xc0100000 + i));
    put2(fma(c, c, a));
    put2(fma(-c, c.yx, abs(c)));
    put2(a < b ? c : b);
    put2(i & 1 ? c : a);
    put2(n[i].xy > 0 ? c.x : c.y);
    PUT(uint4(a < b, a >= b))
    PUT(uint4(a == b, a != b))
    PUT(uint4(c < c.yx, c <= a))
    PUT(uint4(!(c > a), a.x == a.x, a.x != c.x))
    if (a.x < c.x) { c = c.yx; a.x += 1; }
    put2(c);
    put2(a);
}
