// stage cs
// models 4_0 4_1 5_0 5_1
// A tbuffer is a texture with the layout of a cbuffer.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

tbuffer Own : register(t0) { float4 a[2]; float b; float2 c; float3x3 d; int e; float g_[2]; };

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; PUT(a[0]) PUT(a[i & 1]) PUT(float4(b, c, asint(e))) PUT(d[1].xyzz) PUT(d[i % 3].xyzz) PUT(float4(g_[0], g_[1], g_[i & 1], 0))
}
