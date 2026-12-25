// stage cs
// models 4_0 4_1 5_0 5_1
// Arrays of arrays.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; float a[2][3]; int b[2][2][2] = { 1, 2, 3, 4, 5, 6, 7, 8 }; uint x = i & 1, y = i % 3, j, k;
    for (j = 0; j < 2; j++) for (k = 0; k < 3; k++) a[j][k] = j * 10 + k; PUT(float4(a[x][y], a[1][y], a[x][2], a[0][1]))
    a[x][y] = -1; PUT(float4(a[0][0], a[0][1], a[0][2], 0)) PUT(float4(a[1][0], a[1][1], a[1][2], 0))
    PUT(int4(b[x][1][x], b[1][x][x], b[0][0][x], b[1][1][1]))
    a[0] = a[1]; PUT(float4(a[0][0], a[0][1], a[0][2], a[0][y]))
    b[x] = b[1 - x]; PUT(int4(b[0][0][0], b[0][1][1], b[1][0][0], b[1][1][1]))
    b[0][1][x] += 100; PUT(int4(b[0][1][0], b[0][1][1], b[0][x][x], 0))
    b[x][x][0] = b[1][x][1]; PUT(int4(b[0][0][0], b[1][1][0], 0, 0))
}
