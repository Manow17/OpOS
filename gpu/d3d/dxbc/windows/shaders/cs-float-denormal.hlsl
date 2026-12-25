// stage cs
// models 4_0 5_0 5_1
// Numbers under the smallest normal one count as zeros in arithmetic.
#include "world.hlsl"
RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

static const uint small[16] = { 1, 2, 0x400000, 0x7fffff, 0x800000, 0x800001, 0xffffff, 0x1000000, 0x80000001, 0x80400000, 0x807fffff, 0x80800000, 0x80800001, 0x80ffffff, 0x81000000, 0x3f800000 };
[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256;
    float x = asfloat(small[i]);
    float4 y = float4(asfloat(small[(i + 1) & 15]), asfloat(small[(i + 7) & 15]), 1, 0.5);
    PUT(uint4(x < y))
    PUT(uint4(x >= y))
    PUT(uint4(x == y))
    PUT(uint4(x != 0, x > 0, x < 0, x == 0))
    PUT(x + y)
    PUT(x * float4(1e20, 0.5, 2, -1))
    PUT(max(x, float2(1, -1)).xyxy * 2)
    PUT(x * y + y.wzyx)
    PUT(int4(x * 1e38, ceil(x), floor(x), round(x)))
    PUT(uint4(x ? 1 : 2, dot(x, y) > 0, y.xy == 0))
}
