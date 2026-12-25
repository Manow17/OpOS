// stage cs
// models 4_0 4_1 5_0 5_1
// Matrices as parameters and results.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

float3x3 turn(float3x3 m) { return float3x3(m[2], m[0], m[1]); }
void grow(inout float2x2 m, float by) { m *= by; m._m01 = 0; }
float trace(float3x3 m) { return m._11 + m._22 + m._33; }
void rows(float4x4 m, out float4 first, out float4x4 rest) { first = m[0]; rest = m; rest[0] = 0; }
float2x2 pick(bool x, float2x2 a, float2x2 b) { if (x) return a; return b; }

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; float3x3 m = { f[i].xyz, f[i].yzw, f[i].wxy }; PUT(turn(m)[i % 3].xyzz) PUT(trace(turn(turn(m)))) PUT(turn(m)._m00_m11_m22.xyzz)
    float2x2 a = (float2x2)f[i]; grow(a, 3); PUT((float4)a)
    grow(a, a._m10); PUT((float4)a) float4x4 q = { f[i], f[i ^ 1], f[i ^ 2], f[i ^ 3] }; float4 x; rows(q, x, q); PUT(x) PUT(q[0]) PUT(q[1]) PUT(q[3])
    PUT((float4)pick(i & 1, a, (float2x2)q)) PUT((float4)pick(i > 7, a + 1, transpose(a)))
}
