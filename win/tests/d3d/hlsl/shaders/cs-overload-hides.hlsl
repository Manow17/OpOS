// stage cs
// models 4_0 4_1 5_0 5_1
// A function of ours in place of an intrinsic, and beside it.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

float saturate(float x) { return x + 100; }
float3 mine(float3 x) { return x; }
float mine(float x) { return -x; }
int max(int a, int b, int c) { return max(max(a, b), c); }

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; PUT(float4(saturate(f[i].x), mine(f[i].y), mine(f[i].xyz).yz)) PUT(max(n[i].x, n[i].y, n[i].z)) PUT(max(f[i], 0)) PUT(min(n[i], 3))
}
