// stage cs
// models 5_0
// The larger and the smaller of every two floats out of twelve odd ones, and negations.
// Nobody promises which zero is the larger, or which NaN comes out: WARP says one thing or the other.
#include "world.hlsl"
RWByteAddressBuffer o : register(u0);
static const uint T[12] = { 0, 0x80000000, 0x40200000, 0xc0200000, 0x00800000, 0x80800000, 0x3f800000, 0xbf800000, 0x7f800000, 0xff800000, 0x7fc00000, 0xffc00000 };
uint4 bits(float4 f) {
    uint4 b = asuint(f);
    return (b & 0x7fffffff) > 0x7f800000 ? 1 : b << 1 ? b : 0;
}

[numthreads(8, 1, 1)]
void main(uint t : SV_DispatchThreadID) {
    uint z = n[0].x & 0; // so that nothing is worked out by the compiler
    for (uint k = 0; k < 9; k++) {
        uint i = t * 9 + k;
        float a = asfloat(T[(i / 12 + z) % 12]), b = asfloat(T[(i + z) % 12]);
        o.Store4(i * 64, bits(float4(max(a, b), min(a, b), max(-a, b), min(-a, -b))));
        o.Store4(i * 64 + 16, bits(float4(max(a, -a), max(a, 0.5), min(0.5, b), max(b, a))));
    }
}
