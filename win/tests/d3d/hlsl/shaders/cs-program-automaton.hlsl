// stage cs
// models 4_0 4_1 5_0 5_1
// A rule for cells applied over and over to bits.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

uint next(uint s, uint rule) {
    uint r = 0;
    for (uint k = 0; k < 16; k++) {
        uint a = (s >> ((k + 1) & 15) & 1) << 2 | (s >> k & 1) << 1 | (s >> ((k + 15) & 15) & 1); r |= (rule >> a & 1) << k;
    }
    return r;
}

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; uint s = 1u << i, sum = 0; [loop] for (uint k = 0; k < 6; k++) { s = next(s, 30 + i * 16); sum = sum * 3 + s; }
    PUT(uint4(s, sum, 0, 0))
}
