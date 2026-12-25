// stage cs
// models 4_0 4_1 5_0 5_1
// An array too large to be anything but indexed memory.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; uint t[64]; uint k; for (k = 0; k < 64; k++) t[k] = k * 7 + i;
    for (k = 0; k < 32; k++) { uint s = t[k]; t[k] = t[63 - k]; t[63 - k] = s; } PUT(uint4(t[0], t[1], t[63], t[i]))
    t[i * 4] = 1; t[(i * 5) & 63] ^= 0xff; uint sum = 0; for (k = 0; k < 64; k++) sum += t[k] * k; PUT(sum)
    for (k = 1; k < 64; k++) t[k] += t[k - 1]; PUT(uint4(t[63], t[i], t[i * 4], t[t[5] & 63]))
}
