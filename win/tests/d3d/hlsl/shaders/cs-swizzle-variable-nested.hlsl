// stage cs
// models 4_0 4_1 5_0 5_1
// An index into an array and into the parts of what lies there.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; float4 v[3] = { f[i], f[15 - i], f[i ^ 5] }; uint k = i & 3; uint3 at3 = uint3(2, 0, 1); v[i % 3][2] = 50; PUT(v[0]) PUT(v[1])
    PUT(v[2]) v[at3[i % 3]].yx = v[at3.y].zw; PUT(v[0]) PUT(v[1]) PUT(v[2])
    v[at3[i % 3]].w += v[0][at3.z]; PUT(v[1]) PUT(v[at3[(i + 1) % 3]]) PUT(v[2][k] + v[k % 3][k])
    for (uint j = 0; j < 4; j++) v[i % 3][j] += v[(i + 1) % 3][3 - j]; PUT(v[0]) PUT(v[1]) PUT(v[2])
}
