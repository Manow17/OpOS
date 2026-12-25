// stage cs
// models 4_0 4_1 5_0 5_1
// Expressions with effects inside conditions, indices, cases and loop heads.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; uint k = i, s = 0; if (k++ > 3) s = k; PUT(uint4(k, s, 0, 0))
    while (k-- > 2) s += k; PUT(uint4(k, s, 0, 0)) float a[4] = { 1, 2, 3, 4 }; k = 0; s = (uint)a[k++] + (uint)a[k++] * 10; PUT(uint4(s, k, 0, 0))
    switch (k += i & 1) { case 2: s = 1; break; case 3: s = 2; break; } PUT(uint4(s, k, 0, 0))
    for (uint j = 0; j++ < 4;) s += j; PUT(s) do s--; while (s > 3); PUT(s)
    bool b; if (b = s > 2) s = 77; PUT(uint4(b, s, 0, 0))
    s = (k = 4) > 3 ? k-- : ++k; PUT(uint4(s, k, 0, 0))
}
