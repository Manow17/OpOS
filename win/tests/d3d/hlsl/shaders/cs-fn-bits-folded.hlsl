// stage cs
// models 5_0 5_1
// The same for the integer ones.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; PUT(uint4(countbits(255u), reversebits(1u), firstbithigh(256u), firstbitlow(256u)))
    PUT(float4(f16tof32(0x3c00), rcp(4), mad(2, 3, 4), asfloat(0x40000000)))
    PUT(uint4(f32tof16(1.0), firstbithigh(-5), firstbithigh(0u), firstbitlow(0u)))
}
