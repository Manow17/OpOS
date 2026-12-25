// stage cs
// models 4_0 4_1 5_0 5_1
// Places given by packoffset, out of order and by component.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

cbuffer Own : register(b0) {
    float a : packoffset(c3.y); float2 b : packoffset(c1.z); float4 c : packoffset(c0); float3x3 d : packoffset(c5); float e[2] : packoffset(c9);
    float g_ : packoffset(c2); float h : packoffset(c2.w);
};

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; PUT(float4(a, b, g_)) PUT(c) PUT(d[0].xyzz) PUT(d[2].xyzz) PUT(float4(e[0], e[1], e[i & 1], h)) PUT(mul(d, float3(1, 2, i)).xyzz)
}
