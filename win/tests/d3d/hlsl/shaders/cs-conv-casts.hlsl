// stage cs
// models 4_0 4_1 5_0 5_1
// Casts of matrices, vectors and scalars into each other.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; float4 a = f[i]; float2x2 m = (float2x2)a; float3x3 q = { a.xyz, a.yzw, a.zwx }; PUT((float4)m) PUT(float4(m[0], m[1]))
    PUT(float4((float3)q[1], (float)q)) PUT((float4)(float2x2)q)
    float2x2 r = (float2x2)q; PUT((float4)r) int2x2 k = (int2x2)r; PUT((int4)k) PUT(uint4((bool4)a)) PUT(float4((float2)a, (float2)(int2)a))
    float1x4 s = a; PUT((float4)s) float4x1 t = a; PUT((float4)t)
    float4 u = s; PUT(u) float3x3 v = i; PUT(float4(v[0], v[2].z)) PUT((float4)(float2x2)3)
    float1x1 w = a.y; float1 x = w; float y = x; PUT(float4(w, x, y, 1))
}
