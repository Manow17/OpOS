// stage cs
// models 4_0 4_1 5_0 5_1
// Comparisons of integers, and logic.
#include "world.hlsl"
RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256;
    int4 a = n[i], b = n[(i + 1) & 15];
    uint4 u = a, v = b;
    PUT(uint4(a < b))
    PUT(uint4(a <= b))
    PUT(uint4(a > b.x))
    PUT(uint4(a == b))
    PUT(uint4(a != a.yyzz))
    PUT(uint4(u < v))
    PUT(uint4(u >= v))
    PUT(uint4(u > 1000))
    PUT(a & b)
    PUT(a | b)
    PUT(a ^ b)
    PUT(~a)
    PUT(uint4(a < b && u < v))
    PUT(uint4(a < b || !(u < v)))
    PUT(uint4(all(a), any(a > b), all(a == a.x), !any(b)))
}
