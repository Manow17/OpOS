// stage cs
// models 5_0 5_1
// Doubles in a buffer, on places that are a multiple of eight.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

cbuffer Own : register(b2) { float a; double b; float c; double2 d; float e; double g_[2]; float h; };

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; uint2 p, q; asuint(b, p.x, p.y); PUT(p.xyxy)
    asuint(d, p, q); PUT(uint4(p, q)) asuint(g_[1], p.x, p.y); PUT(uint4(p, 0, 0)) PUT(float4(a, c, e, h))
    asuint(g_[i & 1], p.x, p.y); PUT(uint4(p, 0, 0))
}
