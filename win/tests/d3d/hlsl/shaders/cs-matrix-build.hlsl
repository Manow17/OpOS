// stage cs
// models 4_0 4_1 5_0 5_1
// Matrices from rows, from scalars, from other matrices, and lists.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; float2 a = f[i].xy, b = f[i].zw; float2x2 m = float2x2(a, b); PUT((float4)m)
    m = float2x2(a.x, b, a.y); PUT((float4)m) float3x3 q = float3x3(a, b, a, b, 1); PUT(float4(q[0], q[1].x)) PUT(float4(q[2], q[1].z))
    float2x2 r[2] = { m, a, b }; PUT((float4)r[1]) float4x3 s = { m, m, a, 1, i }; PUT(float4(s[1], s[3].z)) PUT(float4(s[2], s[0].x))
    q = float3x3(f[i].xyz, 1, 2, 3, f[i].yzw); PUT(float4(q[1], q[2].x))
    int2x3 k = int2x3(f[i].xyz, n[i].xyz); PUT(int4(k[0], k[1].x))
    float1x3 w = float1x3(1, 2, i); PUT(w[0].xyzz) float3x1 z = float3x1(1, 2, i); PUT(float4(z[0], z[1], z[2], 0))
    float4x4 y = 0; y[2][1] = 5; PUT(y[2]) PUT(y[0]) bool2x2 h = bool2x2(i & 1, i & 2, i & 4, 1); PUT((uint4)h)
}
