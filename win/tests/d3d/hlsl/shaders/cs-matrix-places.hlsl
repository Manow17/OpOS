// stage cs
// models 4_0 4_1 5_0 5_1
// Elements of matrices as places.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; float3x3 m = { f[i].xyz, f[i].yzw, f[i].zwx }; m._m01_m10 = m._m10_m01; PUT(m[0].xyzz) PUT(m[1].xyzz)
    m._11_22_33 = 1; PUT(m[0].xyzz) PUT(m[1].xyzz) PUT(m[2].xyzz)
    m[1].yx = float2(8, 9); PUT(m[1].xyzz) m[2][1] = m[0][2]; PUT(m[2].xyzz)
    m._31 += 5; PUT(m[2].xyzz) m[0] = m[2]; PUT(m[0].xyzz)
    m[0].z *= 2; PUT(m[0].xyzz) m._m00_m11_m22 = m[0]; PUT(m[0].xyzz) PUT(m[1].xyzz) PUT(m[2].xyzz)
    m._m20_m21_m22 -= m[1].zyx; PUT(m[2].xyzz) PUT(m._13_23_33_31)
}
