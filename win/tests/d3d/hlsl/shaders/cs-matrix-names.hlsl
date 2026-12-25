// stage cs
// models 4_0 4_1 5_0 5_1
// Names of elements over rows and columns, of both kinds, on matrices of every shape.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; float4x4 m = { f[0] + i, f[1] - i, f[2] * 2, f[3] }; float2x4 a = (float2x4)m; float4x2 b = (float4x2)m; float1x3 c = f[i].xyz;
    float3x1 d = f[i].yzw; PUT(a._m03_m13_m00_m10) PUT(b._41_42_31_32) PUT(c._m00_m01_m02_m02) PUT(d._11_21_31_31)
    m._m00_m11_m22_m33 = m._m30_m21_m12_m03; PUT(m._11_22_33_44)
    a._14_24 += a._m00; PUT(a[0]) PUT(a[1]) b._m30_m31 = b._m31_m30; PUT(b[3].xyxy)
    c._m02 = 7; d._m10 = c._m02 * 2; PUT(float4(c[0], d._m10)) PUT(m._m12.xxxx) PUT(m._m01_m02.yx.xyxy)
}
