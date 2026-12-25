// stage cs
// models 4_0 4_1 5_0 5_1
// The left side's type is not the one in which it is worked out.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 512; int a = n[i].x & 255; a *= 1.5; PUT(a)
    a += 0.75; PUT(a) a = -5; a /= 2u; PUT(a) a = -5; a >>= 1u; PUT(a)
    uint b = i; b -= 5; PUT(b) b /= -1; PUT(b) b = 10; b *= 0.25; PUT(b)
    float c = f[i].x; c += i; PUT(c) c *= -1; PUT(c) c -= true; PUT(c)
    c /= 2; PUT(c) int4 d = n[i] & 15; d *= f[i].x > 0; PUT(d)
    d.xy += uint2(1, 2); PUT(d) d.zw *= float2(0.5, 2.5); PUT(d)
    bool e = i & 1; e = e | (i & 4); PUT((uint)e) e = e & true; PUT((uint)e)
    e = e ^ true; PUT((uint)e)
}
