// stage cs
// models 5_0 5_1
// Half precision floats to single and back.
#include "world.hlsl"
RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

static const float some[16] = {
    0, -0.0, 1, -1.5, 65504, -65504, 0.00006103515625, 0.000000059604644775390625,
    1.0009765625, 1.00048828125, 0.1, 65519, 65520, 100000, 1e-9, -3.14159 };
[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256;
    uint4 h = uint4(i, 0x3c00 + i, 0xfbf0 + i, 0x03f8 + i);
    PUT(f16tof32(h))
    PUT(f16tof32(0x8000 | (h << 2)))
    PUT(f16tof32(0xabcd0000 | (i * 1000)))
    PUT(f16tof32(uint4(0x7c00, 0xfc00, 0x7bff, 0x0400) + (h.x & 0)))
    PUT(f32tof16(f[i]))
    PUT(f32tof16(some[i])) // rounded towards zero
    PUT(f32tof16(float4(some[i] * 0.3333, asfloat(0x7f800000 + (i & 0)), asfloat(0xff800000 + (i & 0)), i * 0.001)))
    PUT(f32tof16(-f[i].wzyx) | (f32tof16(abs(f[i])) << 16))
}
