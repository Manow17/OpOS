// stage cs
// models 4_0 4_1 5_0 5_1
// Conditions made of vectors by any and all, and bools kept in vectors.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; float4 a = f[i], b = f[15 - i]; uint r = 0; if (any(a > b)) r |= 1; if (all(a.xy > b.xy)) r |= 2; if (any(!(a == b))) r |= 4;
    bool4 c = a > 0; if (c.x && c.w) r |= 8; if (all(c) || !any(c)) r |= 16; c.yz = c.zy; c.x = !c.x; if (c.y) r |= 32; if (c.x == c.z) r |= 64;
    PUT(r) PUT(uint4(c)) bool2 d = c.xy && c.zw; if (d.x | d.y) r = 1; PUT(uint4(d, r, 0))
}
