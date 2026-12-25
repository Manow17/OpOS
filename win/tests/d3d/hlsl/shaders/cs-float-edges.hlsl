// stage cs
// models 4_0 4_1 5_0 5_1
// Floats without a value or without an end, in comparisons.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; float z = f[i].x * 0; float inf = asfloat(0x7f800000 + (i & 0)); float nan_ = asfloat(0x7fc00000 + i);
    PUT(uint4(inf > 1e38, -inf < -1e38, inf == inf, -inf == inf)) PUT(uint4(isinf(inf), isinf(-inf), isnan(nan_), isnan(inf)))
    PUT(uint4(asuint(inf), asuint(-inf), asuint(inf + 1), 0)) PUT(float4(min(inf, 5), max(-inf, 5), saturate(inf), saturate(-inf)))
    PUT(float4(saturate(nan_), min(nan_, 3), max(nan_, 4), clamp(inf, 1, 2)))
}
