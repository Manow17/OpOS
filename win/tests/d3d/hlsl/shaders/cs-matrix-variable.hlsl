// stage cs
// models 4_0 4_1 5_0 5_1
// Rows and elements with a variable index, read and written; a place needs an array around its matrix.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 512; float4x4 m = { f[i] * 1.5, f[i ^ 1] * 1.5, f[i ^ 2] * 1.5, f[i ^ 3] * 1.5 }; uint k = i & 3, l = (i >> 2) & 3, j; float4x4 a[2] = { m, m * 2 };
    row_major float4x4 b[2] = { m, m + 1 }; PUT(m[k]) PUT(float4(m[k][l], m[l][k], m[k].y, m[2][l])) PUT(m[k].zyxw) PUT(a[k & 1][l]) PUT(b[l & 1][k])
    a[k & 1][2] = 1; PUT(a[0][l]) PUT(a[1][l]) PUT(a[k & 1][3])
    b[l & 1][k].yx = f[i].zw; PUT(b[0][k]) PUT(b[1][k]) PUT(b[1][1])
    for (j = 0; j < 4; j++) { m[j] += j; if (j == k) m[j] = 7; m[j][3 - j] *= 2; } PUT(m[0]) PUT(m[1]) PUT(m[2]) PUT(m[3])
    a[1 - (k & 1)]._m01_m10 = 5; PUT(a[0][0]) PUT(a[1][1])
    a[k & 1] = m; PUT(a[0][2]) PUT(a[1][2]) b[l & 1] = a[k & 1]; PUT(b[0][3]) PUT(b[1][0])
}
