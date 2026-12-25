// stage cs
// models 4_0 4_1 5_0 5_1
// Integers wrap around.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; int4 a = n[i], b = n[15 - i]; uint4 c = (uint4)a, d = (uint4)b; PUT(a + b) PUT(a - b) PUT(a * b) PUT(c * d) PUT(-a) PUT(-c) PUT(~a)
    PUT(a * 65537 + b) PUT(c - 1) PUT(a + 0x7fffffff) PUT(a * a) PUT((c + d) / 2) PUT(uint4(a.x++ + 1, ++a.x, a.y-- - 1, --a.y)) PUT(a)
    PUT(uint4(a + b < a)) PUT(uint4(c + d < c))
}
