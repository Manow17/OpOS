// stage cs
// models 4_0 4_1 5_0 5_1
// Comparisons, minimum and maximum, with infinities and NaNs.
#include "world.hlsl"
RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

static const uint odd[16] = {
    0x00000000, 0x80000000, 0x3f800000, 0xbf800000, 0x3f000000, 0x40200000, 0xc0200000, 0x4effffff,
    0x4f000000, 0xcf000000, 0x4f7fffff, 0x4f800000, 0x7f800000, 0xff800000, 0x7fc00000, 0x7149f2ca };
uint4 bits(float4 v) { // any NaN is 1
    uint4 b = asuint(v);
    return (b & 0x7fffffff) > 0x7f800000 ? 1 : b;
}
[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256;
    float x = asfloat(odd[i]);
    float4 y = float4(asfloat(odd[(i + 1) & 15]), asfloat(odd[(i + 3) & 15]), x, 0.5);
    PUT(uint4(x < y))
    PUT(uint4(x <= y))
    PUT(uint4(x > y))
    PUT(uint4(x >= y))
    PUT(uint4(x == y))
    PUT(uint4(x != y))
    PUT(uint4(!(x < y)))
    PUT(uint4(!(x >= y)))
    float4 one = y + 1; // no zeros of two signs below
    PUT(bits(min(x + 2, one)))
    PUT(bits(max(x + 2, one)))
    PUT(bits(clamp(one, -2, x + 2)))
    PUT(uint4(isnan(x), isinf(x), isfinite(x), any(y) + all(y) * 2))
    PUT(asuint(sign(y)))
    PUT(asuint(step(x, y)))
}
