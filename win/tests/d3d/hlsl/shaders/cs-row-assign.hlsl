// stage cs
// models 4_0 4_1 5_0 5_1
// Rows of matrices given on, changed, and taken from vectors that are longer.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; float3x4 m = { f[i], f[i ^ 1], f[i ^ 2] }; float4x3 t = transpose(m); m[0] = m[1] + m[2]; PUT(m[0])
    m[1].xyz = t[0]; PUT(m[1]) m[2] = float4(m[0].xy, m[1].zw); PUT(m[2])
    t[3] = m[0].wzy; PUT(t[3].xyzz) t[0].zx = m[2].xw; PUT(t[0].xyzz)
    float4 v = m[2]; v[0] = t[1][2]; PUT(v) m[0] += v; m[1] *= 2; m[2] = -m[2]; PUT(m[0]) PUT(m[1]) PUT(m[2])
    float3 w = t[0] * t[1]; PUT(w.xyzz) m[1] = 4; PUT(m[1]) PUT(m[1] == m[1].x ? m[0] : m[2])
}
