// stage cs
// models 4_0 4_1 5_0 5_1
// Elements of matrices by name, as values.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; float4x4 m = float4x4(f[i], f[i ^ 1], f[i ^ 2], f[i ^ 3]); PUT(float4(m._m00, m._m13, m._m31, m._m22))
    PUT(float4(m._11, m._24, m._42, m._33)) PUT(m._m00_m01_m02_m03) PUT(m._m00_m10_m20_m30) PUT(m._11_22_33_44) PUT(m._m30_m21_m12_m03)
    PUT(m._11_11_22_22) PUT(m[1]) PUT(m[2].wzyx) PUT(m[1].yx.xyxy) PUT(float4(m[3][0], m[0].z, m[2][1], m[3].w)) PUT(m._m01_m10.yxxy)
    PUT((m + 1)._44_43_42_41) PUT((float4)(float2x2)m)
}
