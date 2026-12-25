// stage cs
// models 4_0 4_1 5_0 5_1
// The same with matrices that are not square.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; float4 p = f[i] + 1, q = f[15 - i] * 2; float2x3 a[2] = { p.xyz, q.xyz, p.yzw, 1, 2, 3 };
    float3x2 b[2] = { p.xy, p.zw, q.xy, p + q, 5, 6 }; row_major float2x4 c[2] = { p, q, p - q, p * q }; uint k = i & 1, l = i % 3, x = (i >> 1) & 1;
    PUT(a[x][k].xyzz) PUT(b[x][l].xyxy) PUT(c[1][k]) PUT(float4(a[x][k][l], b[x][l][k], c[0][k][l], c[1][1][k]))
    a[x][1].yz = 30; b[x][2] = 31; c[x][k].w = 32; PUT(a[0][0].xyzz) PUT(a[1][1].xyzz) PUT(b[0][0].xyxy) PUT(b[1][1].xyxy) PUT(b[0][2].xyxy)
    PUT(c[0][0]) PUT(c[1][1]) a[x][0] = b[0]._m00_m10_m20; PUT(a[0][k].xyzz) PUT(a[1][k].xyzz)
}
