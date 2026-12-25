// stage cs
// models 4_0 4_1 5_0 5_1
// Comparisons between every two of the types.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; float a = f[i].x; int b = n[i].x; uint c = (uint)n[i].y; bool d = i & 1; PUT(uint4(a < b, a > b, b < a, b == a))
    PUT(uint4(a < c, a > c, c < a, c != a)) PUT(uint4(a < d, a > d, d < a, d != a)) PUT(uint4(b < c, b > c, c <= b, c == b))
    PUT(uint4(b < d, b > d, d <= b, d == b)) PUT(uint4(c < d, c > d, d <= c, d != c)) PUT(uint4(b < 0, c < 0, a < 0, b >= -1))
    PUT(uint4(c > -1, c == -1, b == 0xffffffff, c >= 1.5))
}
