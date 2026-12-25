// stage cs
// models 4_0 4_1 5_0 5_1
// Static arrays and structs that functions change with variable indices.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

struct P { float3 at; uint n; };
static P ps[3];
static float grid[2][4];
static bool seen[8];
void put(uint k, float3 v) { ps[k].at = v; ps[k].n = k + 1; seen[k * 2] = true; }
float take(uint a, uint b) { return grid[a][b] + ps[b % 3].n; }

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; uint k, j; for (k = 0; k < 8; k++) seen[k] = false; for (j = 0; j < 2; j++) for (k = 0; k < 4; k++) grid[j][k] = j * 4 + k + i;
    for (k = 0; k < 3; k++) put((k + i) % 3, f[(i + k) & 15].xyz); PUT(float4(ps[0].at, ps[0].n)) PUT(float4(ps[i % 3].at, ps[2].n))
    PUT(float4(take(i & 1, i & 3), take(1, 2), 0, 0)) PUT(uint4(seen[0], seen[1], seen[4], seen[i & 7]))
    grid[i & 1][i & 3] = 50; PUT(float4(grid[0][0], grid[1][1], grid[0][2], grid[1][3]))
}
