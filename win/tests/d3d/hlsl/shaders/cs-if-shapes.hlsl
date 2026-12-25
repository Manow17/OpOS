// stage cs
// models 4_0 4_1 5_0 5_1
// if and else in every shape, with [branch] and [flatten].
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; float4 a = f[i]; float r = 0; if (a.x > 0) r = 1; if (a.y > 0) { r += 2; } else r += 3; if (a.x > a.y) if (a.x > 1) r += 10;
    else r += 20; PUT(r) if (i) ; else r = 0; PUT(r) if (a.x) { } else { r = 7; } PUT(r)
    if (i == 1) r = 1; else if (i == 2) r = 2; else if (i == 3) r = 3; else r = 4; PUT(r)
    [branch] if (a.z < 0) { r += a.z; a = a.wzyx; } else { r -= a.z; } PUT(r) PUT(a)
    [flatten] if (a.w < 0) { a.x = 9; r *= 2; } PUT(r) PUT(a)
    if (!(i & 1)) { if (i & 2) { if (i & 4) r = 1; else r = 2; } else { if (i & 4) r = 3; } } else if (i & 2) { r = 5; } PUT(r)
    if (true) r++; if (false) r = 0; else r++; PUT(r) if (a.x > 0 && a.y > 0 || a.z > 0 && !(a.w > 0)) r = 77; PUT(r)
    if (n[i].x) r += 0.5; PUT(r)
}
