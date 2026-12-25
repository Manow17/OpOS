// stage cs
// models 4_0 4_1 5_0 5_1
// mul of ints, of types that meet, and in rows.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; int3x3 a = { n[i].xyz, n[i].yzw, n[i].zwx }; int3 b = n[15 - i].xyz; uint2x2 c = { 1, 2, 3, i }; float2 d = f[i].xy;
    PUT(mul(a, b).xyzz) PUT(mul(b, a).xyzz) int3x3 e = mul(a, a); PUT(int4(e[0], e[2].z)) PUT(mul(c, uint2(i, 5)).xyxy) PUT(mul(c, d).xyxy)
    PUT(mul(d, c).xyxy) PUT(mul(mul(c, d), c).xyxy) PUT(mul((float2x2)a, d).xyxy) PUT((float)mul((float1x2)d, (float2x1)d))
    float2x2 g = mul((float2x1)d, (float1x2)d); PUT((float4)g) PUT(mul(float2x4(f[i], f[i ^ 1]), f[i]).xyxy)
}
