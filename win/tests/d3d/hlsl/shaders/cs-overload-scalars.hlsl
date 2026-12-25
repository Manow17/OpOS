// stage cs
// models 4_0 4_1 5_0 5_1
// The nearest of several functions of one name is called.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

uint what(float x) { return 1; }
uint what(int x) { return 2; }
uint what(uint x) { return 3; }
uint what(bool x) { return 4; }
uint size(float x) { return 1; }
uint size(float2 x) { return 2; }
uint size(float3 x) { return 3; }
uint size(float4 x) { return 4; }
uint size(float3x3 x) { return 33; }

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; PUT(uint4(what(f[i].x), what(n[i].x), what(i), what(i > 2))) PUT(uint4(what(1.5f), what((int)i), what(2u), what(true)))
    PUT(uint4(what(i + n[i].x), what(i * 1.5), what(n[i].x + 1), what(!i)))
    PUT(uint4(what(f[i].x + i), what(i << 1), what((i > 1) + (i > 2)), what(i & 1 ? 1.5f : f[i].x)))
    PUT(uint4(size(f[i].x), size(f[i].xy), size(f[i].xyz), size(f[i]))) PUT(uint4(size(f[i].xx), size((float3x3)i), size(n[i]), size(n[i].x)))
}
