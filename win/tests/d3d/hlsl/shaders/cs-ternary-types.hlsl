// stage cs
// models 4_0 4_1 5_0 5_1
// The type that comes out of ?: with things of different widths, and matrices.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; bool c = i & 1; float2x2 a = (float2x2)f[i], b = 1; PUT((float4)(c ? a : b)) PUT((float4)(a > 0 ? a : 0))
    bool2x2 d = a > b; PUT((float4)(d ? 1.5 : 2)) uint x = i; int y = -1; PUT(uint4((c ? x : y) > 5, (c ? 1 : -1) < 0, 0, 0)) PUT((c ? 1 : 2) / 2)
    PUT((c ? 1 : 2.0) / 2) half h = c ? 1.h : 2; PUT(h) PUT(float4(c ? f[i].xy : 0, (c ? n[i].xy : i) & 7))
}
