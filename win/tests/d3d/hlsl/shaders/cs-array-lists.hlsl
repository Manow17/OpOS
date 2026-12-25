// stage cs
// models 4_0 4_1 5_0 5_1
// Lists are flattened, whatever braces they have.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

struct S { float a; int2 b; float2x2 m; };

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 512; float4 a[2] = { 1, 2, 3, 4, f[i] }; PUT(a[0]) PUT(a[1])
    float2 b[4] = { { 1, 2 }, 3, 4, f[i].xy, { f[i].z, 5 } }; PUT(float4(b[0], b[1])) PUT(float4(b[2], b[3]))
    S s = { 1, 2, 3, f[i] }; PUT(float4(s.a, s.b, 0)) PUT((float4)s.m)
    S t[2] = { f[i] + 1, 1, 2, 3, { 4, { 5, 6 }, 7, 8, 9, 10 } }; PUT(float4(t[0].a, t[0].b, 0)) PUT((float4)t[0].m) PUT(float4(t[1].a, t[1].b, 0))
    PUT((float4)t[1].m) int c[4] = { n[i] }; PUT(int4(c[3], c[2], c[1], c[0]))
    float4 d = { f[i].xy, 7, 8 }; PUT(d) float e = { 5 }; PUT(e)
    int2x2 q = { 1, 2.5, i, true }; PUT((int4)q) S u = { s }; PUT((float4)u.m)
    float g[] = { 1, 2, 3 }; PUT(float4(g[0], g[1], g[2], g[i % 3]))
    float4 h[] = { f[i], f[i ^ 1] }; PUT(h[1])
}
