// stage cs
// models 4_0 4_1 5_0 5_1
// Quotients and remainders, by zero too.
#include "world.hlsl"
RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256;
    int4 a = n[i], b = n[15 - i];
    uint4 u = a, v = b, s = uint4(i, i >> 1, 3 - min(i, 3), 7);
    PUT(u / v)
    PUT(u % v)
    PUT(u / s)
    PUT(u % s)
    PUT(a / b)
    PUT(a % b)
    PUT(a / (int4)s)
    PUT(a % (int4)s)
    uint4 q = u / v.wzyx, r = u % v.wzyx; // one udiv for both
    PUT(q)
    PUT(r)
    PUT(u / 7)
    PUT(a % 10)
    PUT(a / 8)
}
