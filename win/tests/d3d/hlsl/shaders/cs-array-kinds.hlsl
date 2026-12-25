// stage cs
// models 4_0 4_1 5_0 5_1
// Arrays of bools, of matrices and of small vectors.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; bool a[4] = { true, false, i & 1, i & 2 }; PUT(uint4(a[0], a[1], a[2], a[i & 3]))
    a[i & 3] = !a[i & 3]; PUT(uint4(a[0], a[1], a[2], a[3]))
    float2x2 m[3] = { 1, 2, 3, 4, f[i], f[15 - i] }; PUT((float4)m[i % 3])
    m[i % 3]._m01 = 9; PUT((float4)m[0]) PUT((float4)m[1]) PUT((float4)m[2])
    m[1][1] = m[i % 3][1]; PUT((float4)m[1]) uint3 c[4]; for (uint k = 0; k < 4; k++) c[k] = uint3(k, k * k, i); PUT(uint4(c[i & 3], c[3].y))
    c[i & 3].y++; PUT(uint4(c[0].y, c[1].y, c[2].y, c[3].y))
    float1 d[2] = { 5, 6 }; d[i & 1] = 7; PUT(float4(d[0], d[1], 0, 0)) PUT(uint4(c[c[i & 3].x].z, c[c[1].x][1], 0, 0))
}
