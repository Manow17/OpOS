// stage cs
// models 4_0 4_1 5_0 5_1
// Arrays of everything, with what fills the last register of each.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

struct S { float a; float2 b; };
cbuffer Own : register(b0) { float a[3]; float b; float2 c[2]; float2 d; float3 e[2]; float f_; S s[2]; float g_; float h[2][2]; float k; };

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; uint x = i & 1, y = i % 3; PUT(float4(a[0], a[1], a[2], a[y])) PUT(float4(b, d, f_)) PUT(float4(c[1], c[x])) PUT(e[x].xyzz)
    PUT(e[1].xyzz) PUT(float4(s[x].a, s[x].b, g_)) PUT(float4(s[1].b.y, s[0].a, s[x ^ 1].b[x], 0)) PUT(float4(h[0][1], h[1][0], h[x][1], h[1][x]))
    PUT(float4(h[x][x], k, 0, 0)) float t = 0; for (uint j = 0; j < 3; j++) t += a[j] * j; PUT(t)
    S u = s[x]; PUT(float4(u.a, u.b, 0)) float v[3] = a; PUT(float4(v[y], v[0], v[1], v[2]))
}
