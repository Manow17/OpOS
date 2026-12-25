// stage cs
// models 4_0 4_1 5_0 5_1
// Division and remainder by powers of two and by others, of numbers known to be small.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; uint a = i * 37 + 5; int b = 40 - (int)i * 9; PUT(uint4(a / 10, a % 10, a / 8, a % 8)) PUT(int4(b / 10, b % 10, b / 8, b % 8))
    PUT(int4(b / -8, b % -8, b / 1, b % 1)) PUT(uint4(a / 3 * 3 + a % 3, a * 3 / 3, a % 3 % 2, 1000 / a))
    PUT(int4(b / 3 * 3 + b % 3, (b + 100) / 7, -b / 4, -(b / 4))) PUT(uint4(a / (i + 1), a % (i + 1), (a << 3) / 8, 100 % a))
    int c = b; c /= 4; c %= 3; PUT(c)
}
