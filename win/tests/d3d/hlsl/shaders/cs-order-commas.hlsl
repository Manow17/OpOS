// stage cs
// models 4_0 4_1 5_0 5_1
// The comma, and assignments that are values.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; int a, b, c; a = b = c = i; PUT(int4(a, b, c, 0))
    a = (b = 5, c + b); PUT(int4(a, b, c, 0)) a = (b += 2) * (c = 3); PUT(int4(a, b, c, 0))
    for (a = 0, b = 9; a < b; a++, b -= 2) c += a * b; PUT(int4(a, b, c, 0))
    int d = (a = 7) + 1; PUT(int4(a, d, 0, 0)) float4 e; e.xy = e.zw = f[i].xy; PUT(e)
    e.x = e.y = e.z = 2.5; PUT(e) int k; float q = k = 3.75; PUT(float4(q, k, 0, 0))
    if (a = i & 1) k = 100; PUT(int4(a, k, 0, 0)) while (a = a - 1, a > -5) k++; PUT(int4(a, k, 0, 0))
    float r[2]; r[0] = r[1] = f[i].y; PUT(float4(r[0], r[1], 0, 0)) PUT((1, 2, i))
}
