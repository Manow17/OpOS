// stage cs
// models 4_0 4_1 5_0 5_1
// Members of structs, and elements of arrays in them, for parameters that come out.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

struct S { float2 a; int k[3]; float2x2 m; };
void one(inout float x) { x += 1; }
void two(out int x, int y) { x = y; }
void row(inout float2 r) { r = r.yx * 2; }
void all_(inout S s) { one(s.a.y); two(s.k[1], 5); row(s.m[0]); }

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; S s = { f[i].xy, 1, 2, 3, f[i] }; one(s.a.x); two(s.k[2], i); row(s.a); PUT(float4(s.a, s.k[1], s.k[2]))
    row(s.m[1]); one(s.m._m01); one(s.m[1].x); PUT((float4)s.m)
    all_(s); PUT(float4(s.a, s.k[1], s.k[0])) PUT((float4)s.m)
    S t[2] = { s, s }; all_(t[1]); two(t[0].k[i % 3], 77); PUT(float4(t[1].a, t[0].a)) PUT(int4(t[0].k[0], t[0].k[1], t[0].k[2], t[1].k[1]))
}
