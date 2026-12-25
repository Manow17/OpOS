// stage cs
// models 4_0 4_1 5_0 5_1
// Inverting a matrix by elimination, with rows that change place.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

void solve(inout float2x4 m) {
    if (m[0][0] == 0) { float4 t = m[0]; m[0] = m[1]; m[1] = t; } float d = m[0][0];
    for (uint r = 1; r < 2; r++) { float k = m[r][0]; m[r] = m[r] * d - m[0] * k; } m[0] = m[0] * m[1][1] - m[1] * m[0][1];
}
float det3(float3x3 m) { return dot(m[0], cross(m[1], m[2])); }

float3x3 cofactors(float3x3 m) {
    float3x3 r;
    for (uint j = 0; j < 3; j++) for (uint k = 0; k < 3; k++) r[j][k] = m[(j + 1) % 3][(k + 1) % 3] * m[(j + 2) % 3][(k + 2) % 3] -
        m[(j + 1) % 3][(k + 2) % 3] * m[(j + 2) % 3][(k + 1) % 3];
    return r;
}

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; float2x4 m = { f[i].xy, 1, 0, f[i].zw, 0, 1 }; solve(m); PUT(m[0]) PUT(m[1])
    float3x3 q = { f[i].xyz, f[15 - i].xyz, 1, 2, 3 }; PUT(float4(det3(q), dot(q[0], cofactors(q)[0]), determinant(q), 0))
    float3x3 c = cofactors(q); PUT(c[0].xyzz + 1) PUT(c[2].xyzz + 1)
}
