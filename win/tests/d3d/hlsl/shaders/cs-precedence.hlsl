// stage cs
// models 4_0 4_1 5_0 5_1
// What binds more strongly than what.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; int a = i, b = n[i].x & 31, c = 3; PUT(int4(a + b * c, (a + b) * c, a - b - c, a - (b - c)))
    PUT(int4(a << 1 + 1, a << 1 + b % 3, a + b >> 1, a + (b >> 1))) PUT(int4(a & b == c, (a & b) == c, a | b ^ c & 6, a ^ b | c))
    PUT(int4(a < b == b > a, a == b < c, -a * -b, -a - -b)) PUT(int4(a * b % 7, a * (b % 7), b / 2 * 2, b / (2 * 2)))
    PUT(int4(a > 2 ? b : c + 100, (a > 2 ? b : c) + 100, a ? b ? 1 : 2 : 3, !a + 1)) PUT(int4(~a & 15, ~(a & 15), -a >> 1, -(a >> 1)))
    PUT(int4(a & 1 | b & 2, a & (1 | b) & 2, a || b && c, 7 & 3 + 1)) PUT(float4(1 + 2 * 3 - 4 / 2, 10 - 3 - 2, 2 * 3 % 4, -2 * 3))
    int d = a; d += b *= 2; PUT(int4(d, b, 0, 0)) d = a > 3 ? b = 1 : 2; PUT(int4(d, b, 0, 0))
    PUT(uint4(1 << 2 << 3, 256 >> 2 >> 1, i - 1 + 1, i * 2 + 1 << 2))
}
