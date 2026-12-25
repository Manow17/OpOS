// stage cs
// models 5_0
// The larger and the smaller of every two doubles out of twelve odd ones, and negations.
// Nobody promises which zero is the larger, or which NaN comes out: WARP says one thing or the other.
#include "world.hlsl"
RWByteAddressBuffer o : register(u0);
static const uint T[12] = { 0, 0x80000000, 0, 0x80000000, 0x00100000, 0x80100000, 0x3ff00000, 0xbff00000, 0x7ff00000, 0xfff00000, 0x7ff80000, 0xfff80000 };
uint2 bits(double d) {
    uint x, y; asuint(d, x, y);
    return isnan((float)d) ? 1 : uint2(x, (x | y << 1) ? y : 0);
}

[numthreads(8, 1, 1)]
void main(uint t : SV_DispatchThreadID) {
    uint z = n[0].x & 0; // so that nothing is worked out by the compiler
    for (uint k = 0; k < 9; k++) {
        uint i = t * 9 + k;
        uint p = (i / 12 + z) % 12, q = (i + z) % 12;
        double a = asdouble((uint)(p >> 1 == 1), T[p]), b = asdouble((uint)(q >> 1 == 1), T[q]);
        o.Store2(i * 64 + 0, bits(max(a, b)));
        o.Store2(i * 64 + 8, bits(min(a, b)));
        o.Store2(i * 64 + 16, bits(max(-a, b)));
        o.Store2(i * 64 + 24, bits(min(-a, -b)));
        o.Store2(i * 64 + 32, bits(-a));
        o.Store2(i * 64 + 40, bits(max(a, -a)));
        o.Store2(i * 64 + 48, bits(min(a, 1.0L)));
    }
}
