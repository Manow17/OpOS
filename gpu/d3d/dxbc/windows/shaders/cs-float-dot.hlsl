// stage cs
// models 4_0 4_1 5_0 5_1
// Dot products and what is made of them.
#include "world.hlsl"
RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256;
    float4 a = f[i], b = f[15 - i], c = f[(i + 5) & 15];
    PUT(float4(dot(a.xy, b.zw), dot(a.xyz, b.wzy), dot(a, b), dot(a.xz, a.xz)))
    PUT(float4(dot(-a, abs(b)), saturate(dot(a.xy, b.xy)), saturate(dot(a.xyz, b.xyz)), dot(a, 1)))
    float4x4 m = float4x4(a, b, c, f[i ^ 3]);
    PUT(mul(m, a))
    PUT(mul(a, m))
    PUT(mul((float3x3)m, b.xyz).xyzx)
    PUT(mul(m, transpose(m))[i & 3])
    PUT(float4(cross(a.xyz, b.xyz), determinant((float2x2)m)))
    PUT(float4(reflect(a.xyz, c.xyz), determinant((float3x3)m)))
    PUT(dst(a, b))
}
