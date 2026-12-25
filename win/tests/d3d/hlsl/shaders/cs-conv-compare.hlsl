// stage cs
// models 4_0 4_1 5_0 5_1
// Comparisons give bools for each component.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 512; float4 a = f[i], b = f[15 - i]; int4 c = n[i], d = n[15 - i]; PUT(uint4(a < b)) PUT(uint4(a <= b)) PUT(uint4(a > b))
    PUT(uint4(a >= b)) PUT(uint4(a == b)) PUT(uint4(a != b)) PUT(uint4(a == a.wzyx)) PUT(uint4(c < d)) PUT(uint4((uint4)c < (uint4)d))
    PUT(uint4(c >= d)) PUT(uint4((uint4)c >= (uint4)d)) PUT(uint4(c == d.x)) PUT(uint4(c > 0)) PUT(uint4((c < d) == (a < b))) PUT(uint4(!(c < d)))
    PUT(uint4((c < d) && (a < b))) PUT(uint4((c < d) || (a < b))) PUT((c < d) + (a < b)) PUT(-(c < d))
}
