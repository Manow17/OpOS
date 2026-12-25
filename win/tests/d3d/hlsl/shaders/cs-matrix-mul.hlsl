// stage cs
// models 4_0 4_1 5_0 5_1
// mul in every shape.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 512; float4x4 m = { f[i], f[i ^ 1], f[i ^ 2], f[i ^ 3] }; float4 v = f[15 - i]; float3x3 q = (float3x3)m; float2x3 r = { v.xyz, v.yzw };
    float3x2 s = { v.xy, v.zw, v.yz }; PUT(mul(m, v)) PUT(mul(v, m)) PUT(mul(v, 2)) PUT(mul(3, v)) PUT(mul(v, v)) PUT(mul(v.x, v.y))
    PUT(mul(q, v.xyz).xyzz) PUT(mul(v.xyz, q).xyzz) PUT(mul(r, v.xyz).xyxy) PUT(mul(v.xy, r).xyzz) PUT(mul(s, v.xy).xyzz) PUT(mul(v.xyz, s).xyxy)
    float4x4 p = mul(m, m); PUT(p[0]) PUT(p[3]) float2x2 t = mul(r, s); PUT((float4)t)
    float3x3 u = mul(s, r); PUT(float4(u[0], u[1].x)) PUT(float4(u[2], u[1].z))
    r = mul(r, 2); PUT(float4(r[0], r[1].z)) r = mul(0.5, r); PUT(float4(r[0], r[1].z))
}
