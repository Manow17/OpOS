// stage cs
// models 4_0 4_1 5_0 5_1
// Division and remainder of both signs.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 512; int4 a = n[i]; int4 b = (n[15 - i] & 1023) - 512; b = b == 0 ? 7 : b; a = a == 0x80000000 ? 5 : a; PUT(a / b) PUT(a % b) PUT(-a / b)
    PUT(-a % b) PUT(a / 7) PUT(a % 7) PUT(a / -7) PUT(a % -7) PUT(a / 16) PUT(a % 16) PUT(a / -16) PUT(a % -16)
    uint4 c = (uint4)a, d = (uint4)b; PUT(c / d) PUT(c % d) PUT(c / 7) PUT(c % 7) PUT(c / 16) PUT(c % 16) PUT(c / 0x80000001) PUT(1000 / d)
    a /= b; PUT(a) a = n[i] & 0xffff; a %= b; PUT(a) c /= 3; PUT(c)
    c %= 1000; PUT(c)
}
