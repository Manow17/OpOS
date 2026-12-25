// stage cs
// models 5_0 5_1
// Arithmetic of doubles.
#include "world.hlsl"
RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

void put2(double2 d) { uint4 w; asuint(d.x, w.x, w.y); asuint(d.y, w.z, w.w); PUT(w) } // for a double2 at once fxc mixes the words up
[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256;
    double2 a = f[i].xy, b = f[15 - i].zw, c = double2(asdouble(0x12345678 + i, 0x3ff00000 + i), asdouble(0x9abcdef0 + i, 0xbfe00000 + i));
    double2 e = c * a;
    put2(a + b);
    put2(c + a);
    put2(c - b);
    put2(c * c.yx);
    put2(-c * abs(e));
    put2(min(c, a));
    put2(max(c, a.yx));
    put2(clamp(c, a.x, a.x + 1));
    put2(a * b + c.x);
    put2(c * 0.1L + 3.0L);
    put2(saturate(c * 0.75L));
    put2(saturate(-c));
    put2(saturate(a + 0.25L));
    put2(double2(c.y, a.x));
    put2(dot(a, b));
}
