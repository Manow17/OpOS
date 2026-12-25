// stage cs
// models 4_0 4_1 5_0 5_1
// Intrinsics applied to matrices and to scalars that are spread.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; float2x2 a = (float2x2)f[i], b = (float2x2)f[15 - i]; PUT((float4)max(a, 0)) PUT((float4)lerp(a, b, 0.5)) PUT((float4)floor(a))
    PUT((float4)clamp(a, -1, 1)) PUT((float4)saturate(b)) PUT((float4)mad(a, b, a)) PUT((float4)step(a, b)) PUT((float4)sign(a))
    PUT((float4)min(a, b._m00)) PUT((float4)max(f[i].x, f[i ^ 1])) PUT((float4)abs((int2x2)a)) PUT((float4)frac(a)) PUT((uint4)(uint2x2)isnan(a))
    PUT((float4)fmod(a, 2))
}
