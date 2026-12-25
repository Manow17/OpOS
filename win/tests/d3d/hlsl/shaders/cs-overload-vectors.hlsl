// stage cs
// models 4_0 4_1 5_0 5_1
// The nearest overload by the number of parts and the type, where the argument fits none.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

uint a(float2 x) { return 2; }
uint a(float4 x) { return 4; }
uint b(int x) { return 1; }
uint b(float3 x) { return 3; }
uint c(float x) { return 1; }
uint c(float3x3 x) { return 9; }

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; PUT(uint4(a(f[i].xy), a(f[i]), a(n[i].xy), a(n[i]))) PUT(uint4(b(i), b(n[i].xyz), b(f[i].xyz), b(n[i].x)))
    float3x3 m = 1; PUT(uint4(c(f[i].x), c(m), c(i), c(m[0][0])))
}
