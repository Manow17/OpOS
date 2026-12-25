// stage cs
// models 4_0 4_1 5_0 5_1
// inexact
// Square roots and one over them.
#include "world.hlsl"
RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256;
    float4 a = abs(f[i]) + 0.25, b = i * float4(1, 100, 0.01, 1e10);
    PUT(sqrt(a))
    PUT(sqrt(b))
    PUT(rsqrt(a))
    PUT(rsqrt(b + 1))
    PUT(float4(length(a), distance(a.xy, b.xy), saturate(sqrt(a.x)), sqrt(1e30 * a.y)))
    PUT(float4(rsqrt(b.x * 0), sqrt(b.x * 0), rsqrt(1e30 * a.z), sqrt(a.w * 1e-30)))
}
