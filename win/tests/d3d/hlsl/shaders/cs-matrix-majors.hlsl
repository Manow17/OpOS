// stage cs
// models 4_0 4_1 5_0 5_1
// How a matrix lies in memory changes nothing but the memory.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

struct S { row_major float2x3 a; column_major float2x3 b; float3x2 c; };
cbuffer Own : register(b0) { S s; row_major float4x2 r; float4x2 q; row_major float3x3 t[2]; };

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; PUT(s.a[0].xyzz) PUT(s.a[1].xyzz) PUT(s.b[0].xyzz) PUT(s.b[1].xyzz) PUT(float4(s.c[0], s.c[2])) PUT(float4(r[1], r[3]))
    PUT(float4(q[1], q[3])) PUT(t[1][2].xyzz) PUT(float4(r[i & 3], q[i & 3])) PUT(t[i & 1][i % 3].xyzz) PUT(mul(r, float2(1, i)))
    PUT(mul(q, float2(1, i))) PUT(float4(s.a._m02, s.b._m12, s.c._m21, s.a[i & 1][i % 3]))
    float2x3 z = s.a; PUT(float4(z[1], z[0].x)) z = s.b; PUT(float4(z[1], z[0].x))
    row_major float2x3 y = z; PUT(float4(y[0], y[1].z))
}
