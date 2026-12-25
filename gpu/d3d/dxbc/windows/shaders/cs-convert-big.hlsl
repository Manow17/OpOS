// stage cs
// models 4_0 4_1 5_0 5_1
// inexact
// Unsigned integers above 2^24 as floats, where WARP is sometimes one step off.
#include "world.hlsl"
RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256;
    PUT(float4((uint4)n[i]))
    PUT(float4((uint4)n[i] | 0x80000000))
    PUT(float4(0xffffff70 + i * 8, 0x80000000 + i * 32, 0x7fffff80 + i, 16777210 + i))
}
