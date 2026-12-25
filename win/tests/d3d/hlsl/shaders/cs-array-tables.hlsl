// stage cs
// models 4_0 4_1 5_0 5_1
// Tables that are static and const, and what does with them what.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

static const float weights[8] = { 0.5, 1, 1.5, 2, 2.5, 3, 3.5, 4 };
static const int2 steps[4] = { { 1, 0 }, { 0, 1 }, { -1, 0 }, { 0, -1 } };
static const uint grid[3][3] = { 1, 2, 3, 4, 5, 6, 7, 8, 9 };
static const uint count = 4;
struct Q { float3 a; uint b; };
static const Q things[2] = { { 1, 2, 3, 4 }, { 5, 6, 7, 8 } };
static const float3x3 turn[2] = { { 1, 0, 0, 0, 1, 0, 0, 0, 1 }, { 0, 1, 0, 0, 0, 1, 1, 0, 0 } };

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; PUT(float4(weights[i & 7], weights[3], weights[(i * 3) & 7], weights[count])) PUT(int4(steps[i & 3], steps[2]))
    PUT(uint4(grid[i % 3][(i >> 1) % 3], grid[1][i % 3], grid[i % 3][0], grid[2][1])) PUT(float4(things[i & 1].a, things[i & 1].b))
    PUT(float4(things[1].a, things[0].b)) PUT(mul(turn[i & 1], f[i].xyz).xyzz)
    int2 p = 0; float w = 0; for (uint k = 0; k < count; k++) { p += steps[k] * n[i].xy; w += weights[k + (i & 3)]; } PUT(float4(p, w, 0))
    PUT(turn[i & 1][i % 3].xyzz) float x[count]; for (uint j = 0; j < count; j++) x[j] = weights[j * 2]; PUT(float4(x[0], x[1], x[2], x[i & 3]))
}
