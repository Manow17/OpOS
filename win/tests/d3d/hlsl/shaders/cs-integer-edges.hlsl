// stage cs
// models 4_0 4_1 5_0 5_1
// Integers at the ends of their range.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; int lo = -2147483647 - 1, hi = 2147483647; int4 a = int4(lo, hi, -1, i); PUT(a + 1) PUT(a - 1) PUT(-a) PUT(abs(a)) PUT(a * 2)
    PUT(a >> 31) PUT((uint4)a >> 31) PUT(uint4(a < 0)) PUT(uint4(lo < hi, (uint)lo > (uint)hi, lo - 1 == hi, hi + 1 == lo)) PUT(max(a, 0))
    PUT(min(a, -5)) PUT(a / 3) PUT(a % 7) PUT((uint4)a / 3) PUT((uint4)a % 7) PUT(uint4(4294967295u + i, 0u - i, 65536u * 65537u, 0xffffffffu * i))
}
