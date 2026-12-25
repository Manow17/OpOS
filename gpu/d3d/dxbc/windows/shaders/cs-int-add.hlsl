// stage cs
// models 4_0 4_1 5_0 5_1
// Sums, products and extremes of integers, which wrap around.
#include "world.hlsl"
RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256;
    int4 a = n[i], b = n[15 - i], c = n[(i + 5) & 15];
    uint4 u = a, v = b;
    PUT(a + b)
    PUT(a - b)
    PUT(-a)
    PUT(a * b)
    PUT(a * b + c)
    PUT(c - a * b)
    PUT(u * v + (uint4)c)
    PUT(a * 3 + 7)
    PUT(max(a, b))
    PUT(min(a, b))
    PUT(max(u, v))
    PUT(min(u, v))
    PUT(abs(a))
    PUT(sign(b))
    PUT(clamp(a, -100, 100))
    PUT(clamp(u, 5, 100) + (uint4)dot(a, b))
}
