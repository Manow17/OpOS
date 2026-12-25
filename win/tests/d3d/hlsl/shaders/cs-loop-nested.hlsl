// stage cs
// models 4_0 4_1 5_0 5_1
// Loops three deep whose bounds hang together, with things carried from turn to turn.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; uint a = 1, b = 0;
    for (uint x = 0; x < 4; x++) for (uint y = x; y < 4; y++) for (uint z = 0; z <= y; z++) { uint t = a + b * 3 + x; b = a; a = t & 0xffff; }
    PUT(uint4(a, b, 0, 0)) float4 v = f[i];
    [loop] for (uint k = 0; k < (i & 3) + 1; k++) { v = v.yzwx; [loop] for (uint j = 0; j <= k; j++) { v.x += j; [loop] while (v.y > 3) v.y -= 2; } }
    PUT(v) int m[4] = { 4, 3, 2, 1 };
    for (uint p = 0; p < 3; p++) for (uint q = 0; q < 3 - p; q++) if (m[q] > m[q + 1]) { int t = m[q]; m[q] = m[q + 1]; m[q + 1] = t; }
    PUT(int4(m[0], m[1], m[2], m[3]))
}
