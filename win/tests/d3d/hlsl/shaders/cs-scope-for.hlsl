// stage cs
// models 4_0 4_1 5_0 5_1
// The variable of a for lives on behind it, and may be declared again.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; int s = 0; for (int j = 0; j < 4; j++) s += j; PUT(int4(s, j, 0, 0))
    for (int k = 0, m = 10; k < m; k += 3, m--) s += m; PUT(int4(s, k, m, 0))
    int t; for (t = i & 3; t < 9; t += 4); PUT(t) for (uint u = 0; u < 2; u++) { int j = 50; s += j + u; } PUT(int4(s, j, u, 0))
    { for (int j = 7; j > 0; j -= 2) s -= j; PUT(j) } PUT(j)
}
