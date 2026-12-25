// stage cs
// models 4_0 4_1 5_0 5_1
// Sums and products that a compiler makes shorter, with zeros, ones and signs.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 512; float4 a = f[i]; int4 b = n[i]; uint4 c = (uint4)b; PUT(a * 1) PUT(a + 0 + 1) PUT(a - a) PUT(a * 0 + 1) PUT(a * -1) PUT(-(-a))
    PUT(a / 1) PUT(a * 2 * 0.5) PUT(b * 0) PUT(b + 0) PUT(b ^ b) PUT(b & -1) PUT(b | 0) PUT(c / 1) PUT(c % 1) PUT(b * 8) PUT(c / 8) PUT(c % 8)
    PUT(b - -b) PUT((b << 3) + b) PUT(a * a - a * a) PUT(1 - (1 - a)) PUT((uint)(a.x == a.x)) PUT(max(a, a)) PUT(~~b) PUT(b & 0)
    PUT(b / 2 * 2 + b % 2) PUT((c >> 8) << 8)
}
