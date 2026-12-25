// stage cs
// models 4_0 4_1 5_0 5_1
// Loops that are asked to be unrolled, or not to be.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; float4 a = f[i]; uint s = 0, k; [unroll] for (k = 0; k < 4; k++) s += (uint)(a[k] + 100) * k; PUT(s)
    [unroll(6)] for (k = 0; k < 6; k++) { if (k == i) break; s ^= k << k; } PUT(s)
    [loop] for (k = 0; k < 4; k++) s += k; PUT(s) [fastopt] for (k = 0; k < i; k++) s += 2; PUT(s)
    k = 0; [unroll] while (k < 20) { k += 7; if (k == 14) break; } PUT(k)
    [unroll] do { s++; } while (s < 0); PUT(s)
    [unroll(3)] for (k = 0; k < 3; k++) { [loop] for (uint j = 0; j < i; j++) { s = s * 5 + k; if (s & 64) break; } } PUT(s)
    [loop] [fastopt] for (uint m = 0; m < 3; m++) [unroll] for (uint n_ = 0; n_ < 3; n_++) s += m * n_; PUT(s)
}
