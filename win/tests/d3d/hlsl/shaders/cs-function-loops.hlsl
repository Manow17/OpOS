// stage cs
// models 4_0 4_1 5_0 5_1
// Functions with loops called from loops, where both have the same names inside.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

uint inner(uint k) { uint s = 0; for (uint j = 0; j < k; j++) { if (j == 3) break; s += j + 1; } return s; }

uint outer(uint n_) {
    uint s = 0; [loop] for (uint k = 0; k < n_; k++) { uint j = inner(k); if (j > 5) return s + 100; s += j; } return s;
}

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; PUT(uint4(inner(i), outer(i), outer(3), inner(outer(2))))
    uint s = 0; for (uint j = 0; j < 3; j++) { s += inner(j + (i & 1)); s = s * 2 + outer(j); } PUT(s)
}
