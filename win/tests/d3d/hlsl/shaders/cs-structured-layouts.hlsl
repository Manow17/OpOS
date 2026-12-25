// stage cs
// models 5_0 5_1
// Elements of a structured buffer lie close together, matrices by columns unless said otherwise.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

struct S { float3 a; float2x2 m; bool b; int2 c[2]; row_major float2x3 k; float e; };
RWStructuredBuffer<uint4> raw : register(u1);
ByteAddressBuffer same : register(t0);
StructuredBuffer<S> s : register(t1);

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; S x = s[i & 1]; PUT(asuint(x.a).xyzz) PUT(asuint((float4)x.m)) PUT(uint4(x.b, x.c[0], 0)) PUT(uint4(x.c[1], x.c[i & 1]))
    PUT(asuint(x.k[1]).xyzz) PUT(asuint(float4(x.e, x.k[0]))) PUT(asuint(s[0].k[i & 1]).xyzz) PUT(asuint(s[1].m[i & 1]).xyxy)
    PUT(s[i & 1].c[(i >> 1) & 1].xyxy)
}
