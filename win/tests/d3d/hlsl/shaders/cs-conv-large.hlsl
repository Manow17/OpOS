// stage cs
// models 4_0 4_1 5_0 5_1
// inexact
// Integers beyond 2^24, of which a float holds only the upper digits; WARP is off by one in the last of them.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; PUT((float4)(uint4)n[i]) PUT((float4)n[i]) PUT((float4)tu[uint2(i & 7, i >> 3)]) PUT((float4)(n[i] * 0x10001))
}
