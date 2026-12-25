// stage cs
// models 4_0 4_1 5_0 5_1
// break out of the nearest loop, from deep inside.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; uint s = 0, j, k; for (j = 0; j < 6; j++) { if (j > 1) { if (i & 1) { if (j * j > i) break; } else if (j > i) break; } s += j; }
    PUT(uint4(s, j, 0, 0)) for (j = 0; j < 5; j++) { for (k = 0; k < 5; k++) { if (j * k > i) break; s++; } if (k == 3) break; }
    PUT(uint4(s, j, k, 0)) bool on = false;
    for (j = 0; j < 10 && !on; j++) { for (k = 0; k < 10; k++) if (j * 10 + k == i * 3) { on = true; break; } } PUT(uint4(on, j, k, 0))
    j = 0; [loop] while (true) { do { j++; if (j % 5 == 4) break; } while (j < i); if (j > 12) break; j += 2; } PUT(j)
    for (j = 0; ; j++) { s += j; if (s > 60) break; else s++; } PUT(uint4(s, j, 0, 0))
}
