// stage cs
// models 4_0 4_1 5_0 5_1
// inexact
// Lengths, square roots, normalize, refract.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; float4 a = f[i], b = f[15 - i]; PUT(length(a)) PUT(distance(a, b)) PUT(sqrt(abs(a))) PUT(rsqrt(abs(a) + 1)) PUT(normalize(a + 100))
    PUT(normalize(float3(3, 0, 4)).xyzz) PUT(rcp(abs(a) + 1)) PUT(length(a.xy - b.xy))
    PUT(refract(normalize(float3(1, -1, 0)), float3(0, 1, 0), 0.5).xyzz) PUT(reflect(normalize(a.xyz + 50), float3(0, 0, 1)).xyzz)
    PUT(normalize(abs(a.xy) + 1).xyxy) PUT(lit(0.5, 0.25, 2))
}
