// stage cs
// models 4_0 4_1 5_0 5_1
// Conversions between floats and integers, of negative, huge and strange numbers.
#include "world.hlsl"
RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

static const uint odd[16] = {
    0x00000000, 0x80000000, 0x3f7fffff, 0xbf7fffff, 0x3f000000, 0x40200000, 0xc0200000, 0x4effffff,
    0x4f000000, 0xcf000000, 0x4f7fffff, 0x4f800000, 0x7f800000, 0xff800000, 0x7fc00000, 0x7149f2ca };
[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256;
    float x = asfloat(odd[i]);
    PUT(int4(f[i]))
    PUT(uint4(f[i]))
    PUT(int4(x, -x, int(abs(x)), int(x + 0.5)))
    PUT(uint4(x, -x, uint(abs(x)), uint(x + 0.5)))
    PUT(float4(n[i]))
    PUT(float4((uint4)n[i] & 0xffffff))
    PUT(float4(-n[i]))
    PUT(float4(int(0x7fffff80 + i), int(0x80000000 + i * 32), int(16777210 + i), 16777200 + i))
    PUT(float4((bool4)n[i]))
    PUT(uint4((bool4)f[i]))
    PUT(asfloat(n[i] & 0x3fffffff))
}
