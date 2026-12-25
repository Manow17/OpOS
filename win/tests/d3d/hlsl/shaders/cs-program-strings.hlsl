// stage cs
// models 4_0 4_1 5_0 5_1
// Digits of a number, as text in words, and read again.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; uint v = (uint)n[i].x % 100000, d[5]; int k; for (k = 4; k >= 0; k--) { d[k] = v % 10; v /= 10; } uint2 text = 0;
    for (k = 0; k < 5; k++) text[k >> 2] |= (d[k] + '0') << (k & 3) * 8; PUT(uint4(text, d[0], d[4]))
    uint r = 0; for (k = 0; k < 5; k++) { uint c = text[k >> 2] >> (k & 3) * 8 & 0xff; if (c == '0' && r == 0) continue; r = r * 10 + c - '0'; }
    PUT(r)
}
