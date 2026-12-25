// stage cs
// models 4_0 4_1 5_0 5_1
// Vectors and matrices of one element, and arrays of one.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; float1 a = f[i].x; int1 b = i; float1x1 c = a; float d[1] = { a }; struct { float1 x; } e = { a }; PUT(float4(a, b, c, d[0]))
    PUT(float4(a.x, c._m00, c[0], c[0][0])) PUT(float4(e.x, e.x.x, a + b, a * c))
    a.x = 5; c._11 = 6; d[0] += 1; PUT(float4(a, c, d[0], d[i & 0])) PUT(float4(max(a, c._11), a > b, dot(a, a), mul(a, 3)))
    float2 v = a; v.xy = b; PUT(v.xyxy)
}
