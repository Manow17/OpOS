// stage cs
// models 4_0 4_1 5_0 5_1
// Every scalar and vector in a buffer, and where it crosses into the next register.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

cbuffer Own : register(b1) { int a; int3 b; uint2 c; int3 d; bool e; uint g_; bool2 h; int4 k; int l; float m; };
cbuffer Two : register(b0) { float p; float2 q; float2 r; float3 s; float u; float4 v; float w; };

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; PUT(int4(a, b)) PUT(uint4(c, e, g_)) PUT(d.xyzz) PUT(uint4(h, e && h.x, 0)) PUT(k) PUT(int4(l, asint(m), 0, 0)) PUT(float4(p, q, u))
    PUT(float4(r, w, 0)) PUT(float4(s, 0)) PUT(v) PUT(uint4(h ? 1 : 2, !e, 0))
}
