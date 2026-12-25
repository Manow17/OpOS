// stage cs
// models 4_0 4_1 5_0 5_1
// Every operator that assigns.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 512; int4 a = n[i]; int4 b = n[15 - i]; a += b; PUT(a)
    a -= 3; PUT(a) a *= b; PUT(a) a &= 0xffff; PUT(a) a |= b; PUT(a)
    a ^= 0x55; PUT(a) a /= 9; PUT(a) a %= 100; PUT(a) a <<= 3; PUT(a)
    a >>= 1; PUT(a) float4 c = f[i]; c += 1; PUT(c) c -= f[15 - i]; PUT(c)
    c *= 0.5; PUT(c) c /= 4; PUT(c) c %= 1; PUT(c) float2 d = c.xy; d.y += d.x; d.x -= d.y * 2; PUT(d.xyxy)
    uint e = i; e += e += 2; PUT(e) e = (e *= 3) + 1; PUT(e)
}
