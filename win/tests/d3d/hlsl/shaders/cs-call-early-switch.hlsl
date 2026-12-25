// stage cs
// models 4_0 4_1 5_0 5_1
// Returns in switches, in loops and beside breaks. None under a condition in a switch in a loop: fxc forgets such a return and goes on.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

uint a(uint x) {
    switch (x) { case 0: return 10; case 1: x = 50; break; case 2: case 3: if (x == 2) return 11; break; default: return 12; } return x;
}

uint b(uint x) {
    uint r = 0;
    for (uint k = 0; k < 8; k++) {
        switch ((x + k) & 3) {
            case 0: r += 1; break; case 1: if (r > 4) r = 1; r += 2; break; case 2: r *= 2; break; default: if (k > 5) r += 100; break;
        }
        r++;
    }
    return r;
}

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; PUT(uint4(a(i & 3), a(i), a(2), a(9))) PUT(uint4(b(i), b(i + 1), b(0), b(i * 3)))
    uint t = 0; for (uint k = 0; k < 6; k++) t = t * 13 + a(k); PUT(t)
}
