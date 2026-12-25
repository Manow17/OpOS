// stage cs
// models 4_0 4_1 5_0 5_1
// Loops that must be unrolled for what is in them.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; float4 v = f[i]; float3x3 m = 0; uint k; for (k = 0; k < 4; k++) v[k] = v[3 - k] + k; PUT(v)
    for (k = 0; k < 3; k++) m[k][k] = k + 1; for (k = 0; k < 3; k++) m[k] += v.xyz * k; PUT(m[0].xyzz) PUT(m[1].xyzz) PUT(m[2].xyzz)
    for (k = 0; k < 3; k++) for (uint j = k; j < 3; j++) { float t = m[k][j]; m[k][j] = m[j][k]; m[j][k] = t; } PUT(m[0].xyzz) PUT(m[2].xyzz)
    struct { float a[4]; float2 b; } s; for (k = 0; k < 4; k++) s.a[k] = k * i; for (k = 0; k < 2; k++) s.b[k] = s.a[k + 1];
    PUT(float4(s.a[2], s.a[3], s.b))
}
