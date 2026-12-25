// stage cs
// models 4_0 4_1 5_0 5_1
// Buffers with structs behind short ends, arrays of one, and unused parts.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

struct S { float2 a; float b; };
cbuffer Own : register(b0) { float x; S s; float y; float one[1]; float2 z; S t[1]; float w; float3 unused; float4 last; };

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; PUT(float4(x, s.a, s.b)) PUT(float4(y, one[0], z)) PUT(float4(t[0].a, t[0].b, w)) PUT(last)
    S u = s; u.a += t[0].a; PUT(float4(u.a, u.b, one[i & 0]))
}
