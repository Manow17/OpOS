// stage cs
// models 4_0 4_1 5_0 5_1
// Overloads by type and size and number of parameters.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

uint a(float2 x, int y) { return 1; }
uint a(float2 x, float y) { return 2; }
uint a(float2 x) { return 3; }
uint a(int2 x) { return 4; }
uint a(int2 x, int2 y) { return 5; }
uint a() { return 6; }
uint b(float3x3 m) { return 1; }
uint b(float4x4 m) { return 2; }
uint b(int4 v) { return 3; }
struct S { float x; };
struct T { float x; int y; };
uint c(S s) { return 1; }
uint c(T s) { return 2; }
uint c(float s[2]) { return 3; }
uint c(float s[3]) { return 4; }

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; PUT(uint4(a(f[i].xy, n[i].x), a(f[i].xy, f[i].x), a(f[i].xy), a(n[i].xy)))
    PUT(uint4(a(n[i].xy, n[i].zw), a(), a(f[i].xy, (int)i), a((float2)n[i].xy, 1.5f)))
    float3x3 m = 1; float4x4 k = 2; S s = { 1 }; T t = { 2, 3 }; float x[2] = { 1, 2 }; float y[3] = { 1, 2, 3 }; PUT(uint4(b(m), b(k), b(n[i]), 0))
    PUT(uint4(c(s), c(t), c(x), c(y)))
}
