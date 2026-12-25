// stage cs
// models 4_0 4_1 5_0 5_1
// Matrices of every shape in a buffer, by columns and by rows.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

cbuffer Own : register(b0) { float2x2 a; float b; float3x4 c; row_major float3x2 d; float e; float4x3 g_; };
cbuffer Two : register(b1) { int3x3 h; row_major uint2x3 k; bool2x2 l; float1x3 m; float3x1 q; };

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; PUT((float4)a) PUT(float4(b, e, 0, 0)) PUT(c[0]) PUT(c[2]) PUT(c[i % 3]) PUT(float4(d[0], d[2])) PUT(d[i % 3].xyxy) PUT(g_[3].xyzz)
    PUT(g_[i & 3].xyzz) PUT(int4(h[1], h[i % 3][2])) PUT(uint4(k[1], k[i & 1][i % 3])) PUT((uint4)(l ? 1 : 0)) PUT(asint(m[0]).xyzz)
    PUT(int4(asint(q[0]), asint(q[1]), asint(q[2]), 0)) PUT(mul(c, float4(1, 2, 3, i))[i % 3]) PUT(a[i & 1].xyxy)
}
