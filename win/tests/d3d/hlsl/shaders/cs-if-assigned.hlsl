// stage cs
// models 4_0 4_1 5_0 5_1
// What is set in only one of the ways, in several variables at once.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; int a = 1, b = 2, c = 3; float4 v = 0; if (i & 1) { a = 5; c = a + b; v.xz = f[i].xy; }
    else { b = 6; if (i & 2) { int t = a; a = b; b = t; v.w = 4; } } PUT(int4(a, b, c, 0)) PUT(v)
    if (i > 4) { a = b = c = 0; v = 1; } else { v.y = a; if (v.y > 5) { v.y = 5; c = v.y; } } PUT(int4(a, b, c, 0)) PUT(v)
    bool d; if (i & 4) d = a > b; else d = v.x > 0; if (d) c++; PUT(int4(d, c, 0, 0))
    uint k = i; if (k > 3) k -= 4; if (k > 1) k -= 2; if (k > 0) k--; PUT(k)
}
