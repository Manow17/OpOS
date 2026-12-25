// stage cs
// models 4_0 4_1 5_0 5_1
// The four roundings and the fraction.
#include "world.hlsl"
RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256;
    float4 a = f[i], h = float4(i, i + 0.5, -0.5 - i, i * 0.25);
    float4 big = h * 4194304 + 0.5;
    PUT(floor(a)) PUT(floor(h))
    PUT(ceil(a)) PUT(ceil(h))
    PUT(round(a)) PUT(round(h))
    PUT(trunc(a)) PUT(trunc(h))
    PUT(frac(a)) PUT(frac(h))
    PUT(float4(floor(big.x), ceil(big.y), round(big.z), trunc(big.w)))
    float4 whole;
    PUT(modf(a, whole))
    PUT(whole)
}
