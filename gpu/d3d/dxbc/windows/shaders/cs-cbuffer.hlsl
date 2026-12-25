// stage cs
// models 4_0 4_1 5_0 5_1
// Constant buffers by a fixed and a computed index, past the end as well.
#include "world.hlsl"
RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256;
    PUT(f[3])
    PUT(f[i])
    PUT(n[i].wzyx)
    PUT(f[(i + 3) & 15] + f[5] * g[i & 3])
    PUT(float4(f[2].w, f[i].z, g[1].y, g[3 - (i & 3)].x))
    PUT(f[(uint)n[i].x & 15])
    PUT(f[(i & 7) + 8].yxwz)
    PUT(-f[i] + abs(f[15 - i]))
    PUT(f[15][i & 3])
    PUT(uint4(n[i][i >> 2], n[7].x, n[8].y, n[i ^ 1].z))
}
