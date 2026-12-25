// stage cs
// models 5_0 5_1
// Masked sums of absolute differences.
#include "world.hlsl"
RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256;
    uint4 a = n[i], b = n[15 - i];
    PUT(msad4(a.x, b.xy, uint4(0, 1, 2, i)))
    PUT(msad4(a.y & 0xff00ffff, b.zw, 0))
    PUT(msad4(0, b.xz, a))
    PUT(msad4(0x01020304 * (i + 1), a.xy, b.wwww))
    PUT(msad4(0x01020304, uint2(0x00010203, 0x04050607) * i, 0))
}
