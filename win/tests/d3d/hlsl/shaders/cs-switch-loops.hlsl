// stage cs
// models 4_0 4_1 5_0 5_1
// Switches in loops and loops in switches; a break leaves the switch only.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; uint s = 0, k;
    [loop] for (k = 0; k < 8; k++) {
        switch ((k + i) & 3) { case 0: break; case 1: s += 1; break; case 2: if (k & 1) break; s += 10; break; default: s *= 2; break; } s += 100;
    }
    PUT(uint4(s, k, 0, 0))
    switch (i & 3) {
        case 0: for (k = 0; k < 5; k++) { if (k == 3) break; if (k == 1) continue; s++; } s += 1000; break;
        case 1: { [loop] while (s > 50) s -= 50; break; } default: s = 7; break;
    }
    PUT(s) uint state = 0, steps = 0;
    [loop] while (state != 4) {
        switch (state + 0) {
            case 0: state = i & 1 ? 2 : 1; break; case 1: steps += 5; state = 3; break; case 2: steps += 2; state = steps > 5 ? 3 : 0; break;
            case 3: state = steps < i ? 0 : 4; break;
        }
        steps++;
    }
    PUT(steps)
}
