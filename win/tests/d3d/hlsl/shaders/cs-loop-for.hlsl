// stage cs
// models 4_0 4_1 5_0 5_1
// for in all its forms.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; uint s = 0, j; for (j = 0; j < 5; j++) s += j; PUT(uint4(s, j, 0, 0))
    for (; j < 8;) j += 2; PUT(j) for (;;) { if (j > 20) break; j += i + 1; } PUT(j)
    for (int k = 5; k >= 0; k--) s = s * 2 + k; PUT(s) for (float x = 0; x < 1; x += 0.25) s++; PUT(s)
    for (uint m = 1; m < 1000; m *= 3) s += m; PUT(s) for (uint q = 0; q < 0; q++) s = 0; PUT(s)
    for (uint r = 0; r < i; r++) { } PUT(s) for (uint t = i; t--;) s += t; PUT(s)
    for (uint u = 0; u < 3; ++u) for (uint v = u; v < 3; ++v) s = s * 3 + u * v; PUT(s)
    for (int w = -3; w <= 3; w += 2) s ^= w; PUT(s)
}
