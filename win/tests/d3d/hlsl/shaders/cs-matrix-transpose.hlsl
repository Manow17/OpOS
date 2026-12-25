// stage cs
// models 4_0 4_1 5_0 5_1
// transpose, determinant, identity, and casts to smaller ones.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; float4x4 m = { f[i], f[i ^ 1], f[i ^ 2], f[i ^ 3] }; float2x3 a = { f[i].xyz, f[i ^ 1].xyz }; float4x4 t = transpose(m); PUT(t[0])
    PUT(t[1]) PUT(t[3]) float3x2 b = transpose(a); PUT(float4(b[0], b[1])) PUT(b[2].xyxy) PUT(mul(transpose(m), f[i])) PUT(transpose(m)[i & 3])
    PUT(determinant(float2x2(1, 2, 3, 4))) PUT(determinant((float2x2)m)) PUT(determinant(float3x3(1, 0, i, 0, 2, 0, 0, 0, 3)))
    PUT((float4)(float2x2)t) PUT(((float3x3)m)[1].xyzz) PUT(((float2x4)m)[1])
}
