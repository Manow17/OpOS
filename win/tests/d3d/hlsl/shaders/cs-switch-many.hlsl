// stage cs
// models 4_0 4_1 5_0 5_1
// A switch with many cases, holes between them and numbers far apart.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; uint r = 0;
    for (uint k = 0; k < 2; k++) {
        switch (i + k * 3) {
            case 0: r += 3; break; case 1: r += 14; break; case 2: r += 15; break; case 3: r ^= 92; break; case 4: r += 65; break; case 6: r -= 35;
            break; case 7: case 9: r *= 8; break; case 11: r += 97; break; case 12: { if (k) r += 9; else r += 32; break; } case 15: r = r * 3 + 8;
            break; case 1000: r = 0; break; default: r += 1; break;
        }
    }
    PUT(r) switch (n[i].x >> 30) { case -2: r = 1; break; case -1: r = 2; break; case 0: r = 3; break; case 1: r = 4; break; } PUT(r)
}
