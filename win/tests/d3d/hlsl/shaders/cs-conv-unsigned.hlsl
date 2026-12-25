// stage cs
// models 4_0 4_1 5_0 5_1
// Ints that meet uints become uints.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; int a = (int)i - 8; uint b = asuint(n[i].x & 15) + 1; PUT(uint4(a / b, a % b, a * b, a >> 1))
    PUT(uint4(a < b, a > b, a <= b, a == b - 3)) PUT(uint4((a + b) >> 1, (a - b) >> 28, (uint)a >> 28, a >> 28))
    PUT(uint4(min(a, b), max(a, b), a & b, a | b)) PUT(float4(a + b, (float)a + b, a * 1u, a * 1.0)) PUT(float4(a / 2, a / 2u, a / 2.0, b / 2))
    int c = a; c += b; uint d = b; d += a; PUT(uint4(c, d, c < 0, d < 0))
    c = a; c /= b; d = b; d *= a; PUT(uint4(c, d, c >> 4, d >> 4))
}
