// stage cs
// models 4_0 4_1 5_0 5_1
// A scalar for a vector, of each type.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; float4 a = 2; PUT(a) a = f[i].y; PUT(a)
    a = n[i].x > 0; PUT(a) a = i; PUT(a) int4 b = i; b.yz = 7; PUT(b)
    b.xw += 3; PUT(b) uint4 c = f[i].x > 0 ? 5 : i; PUT(c)
    float3 d = i + 0.5; d.xy = i; PUT(d.xyzz) bool4 e = i & 1; PUT(uint4(e))
    e.yw = false; PUT(uint4(e)) float4 g = f[i] + 1; PUT(g)
    g = 1 - f[i]; PUT(g) g *= i; PUT(g) g = g > 2; PUT(g)
}
