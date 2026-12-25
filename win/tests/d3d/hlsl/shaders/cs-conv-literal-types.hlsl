// stage cs
// models 4_0 4_1 5_0 5_1
// A number without a suffix takes the other side's type.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; int a = (int)i - 8; uint b = i; float c = f[i].x; PUT(uint4(a / 2, a / -2, a % 5, a % -5))
    PUT(uint4(b / 2, b - 20 > 0, b * -1, b * 3 / 2)) PUT(float4(a / 2, a * 0.5, c / 2, b * 0.5)) PUT(uint4(a > -1, b > -1, a < 0, b < 5))
    PUT(uint4(a >> 1, b >> 1, (a + 0) >> 31, (a + 0u) >> 31)) PUT(float4(c + 1, 1 - c, c * 2 + 1, 3 / 4 + c))
    PUT(uint4(a == -1, b == -1, i == 3.0, i * 1.5))
}
