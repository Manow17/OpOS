// stage cs
// models 4_0 4_1 5_0 5_1
// continue goes to the step of a for, and to the test of a while and a do.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; uint s = 0, k; for (k = 0; k < 10; k++) { if (k % 3 == i % 3) continue; s = s * 2 + k; } PUT(uint4(s, k, 0, 0))
    k = 0; while (k < 10) { k++; if (k & 1) continue; s += k; if (k == 6) continue; s *= 2; } PUT(uint4(s, k, 0, 0))
    k = 0; do { k++; if (k < i) continue; s ^= k; } while (k < 9); PUT(uint4(s, k, 0, 0))
    for (k = 0; k < 4; k++) {
        for (uint j = 0; j < 4; j++) { if (j == k) continue; if (j > i) break; s += j * 10 + k; } if (k == 2) continue; s *= 3;
    }
    PUT(s) for (k = 0; k < i; k++) { if (k & 1) { if (k & 2) continue; s++; } else { s += 2; continue; } s *= 5; } PUT(s)
}
