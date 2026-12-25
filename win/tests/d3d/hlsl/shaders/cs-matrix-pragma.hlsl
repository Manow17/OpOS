// stage cs
// models 4_0 4_1 5_0 5_1
// pack_matrix holds for what is declared after it.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

cbuffer A : register(b0) { float2x4 a; };
#pragma pack_matrix(row_major)
cbuffer B : register(b1) { int2x4 b; column_major int2x4 c; };
struct S { float3x3 m; };
StructuredBuffer<S> s : register(t1);
#pragma pack_matrix(column_major)
cbuffer C : register(b2) { float2x4 d; S e; };

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; PUT(a[0]) PUT(a[1]) PUT(b[0]) PUT(b[1]) PUT(c[0]) PUT(c[1]) PUT(d[0]) PUT(d[1]) PUT(e.m[1].xyzz) PUT(e.m[i % 3].xyzz)
    PUT(asuint(s[1].m[1].xyzz)) PUT(b[i & 1]) PUT(c[i & 1]) PUT(d[i & 1])
}
