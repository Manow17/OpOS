// stage cs
// models 5_0 5_1
// Comparing doubles, and turning them into every type and back.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; double a = f[i].x, b = f[15 - i].x; PUT(uint4(a < b, a <= b, a == b, a != b)) PUT(uint4(a > b, a >= b, a > 0, !(a < 1)))
    PUT(uint4((bool)a, (int)-abs(a), (uint)abs(a), (float)a > 1))
    double c = n[i].x >> 8 | 1; double d = (uint)n[i].x >> 8; uint2 x, y; asuint(double2(c, d), x, y); PUT(uint4(x, y)) PUT((int)abs(c)) PUT((uint)d)
    double e = i & 1; PUT((float)(e + 0.5L)) double g_ = a + b * 2; PUT((float)g_) PUT((float)(a * b - c * 0))
}
