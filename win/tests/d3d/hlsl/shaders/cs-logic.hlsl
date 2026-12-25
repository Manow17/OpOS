// stage cs
// models 4_0 4_1 5_0 5_1
// && || and ! on bools, numbers and vectors, with the comparisons that make them.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; float4 a = f[i], b = f[i ^ 1]; int4 c = n[i]; bool x = a.x > 0, y = c.x, z = i & 1; PUT(uint4(x && y, x || y, !x && z, !(x || z)))
    PUT(uint4(x && y || z, x && (y || z), x || y && z, !x == y)) PUT(uint4(a > 0 && b > 0)) PUT(uint4(a > 0 || c > 0)) PUT(uint4(!(a > 0)))
    PUT(uint4(a.xy && c.xy, a.x && 1, i || 0)) PUT(uint4(any(a), all(a), any(c), all(c))) PUT(uint4(x < y, x > y, x <= y, x == !y))
    PUT(uint4(!!i, !a.x, !-1, !0.5)) PUT(uint4(a > b == b < a)) PUT(uint4(1 < 2 < 3, 3 > 2 > 1, i < 2 < 1, 0))
    PUT(uint4((a.x > 0) ^ (a.y > 0), (a.x > 0) | z, (a.x > 0) & z, x != z))
}
