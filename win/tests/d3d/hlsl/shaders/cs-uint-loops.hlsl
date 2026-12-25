// stage cs
// models 4_0 4_1 5_0 5_1
// Loops that count down with unsigned numbers and end by wrapping.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; uint s = 0; [loop] for (uint k = i; k != 0xffffffff; k--) s += k + 1; PUT(uint4(s, k, 0, 0))
    uint m = 0; [loop] for (k = 0xfffffffe; k > 5; k++) m++; PUT(uint4(m, k, 0, 0))
    int t = 0; [loop] for (int j = 3; j >= -(int)i; j -= 2) t = t * 2 + (j & 1); PUT(int4(t, j, 0, 0))
}
