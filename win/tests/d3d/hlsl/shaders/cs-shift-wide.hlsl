// stage cs
// models 4_0 4_1 5_0 5_1
// Shifts that make fields, by numbers beyond the width too.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; uint a = (uint)n[i].x; int b = n[i].y; PUT(uint4(a >> 4 & 15, (a >> 8) & 255, a >> 24, a << 28 >> 28))
    PUT(int4(b << 24 >> 24, b >> 8 & 255, b << 16 >> 28, b >> 31 & 1)) PUT(uint4(a << (i * 4), a >> (i * 4), b >> (i * 4), 1u << (i + 20)))
    PUT(uint4((a & 0xff) << 8 | a >> 8 & 0xff, a ^ a >> 1, a & a - 1, a & (uint)-(int)a))
    a <<= i; b >>= i; PUT(uint4(a, b, 0, 0))
}
