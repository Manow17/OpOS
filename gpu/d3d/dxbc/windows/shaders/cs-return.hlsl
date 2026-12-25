// stage cs
// models 4_0 4_1 5_0 5_1
// Ways out: of main, of functions, out of loops and switches.
#include "world.hlsl"
RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

uint find(uint x) { [loop] for (uint k = 0; k < 16; k++) { if ((uint)n[k].x % 5 == x) return k; if (k * x > 40) return 1000; } return 2000; }
[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256;
    PUT(uint4(find(i & 7), i, 0, 0))
    if (i == 3) return;
    PUT(f[i])
    [loop] for (uint k = 0; k < 8; k++) {
        if (k == i) { PUT(f[k] * 2) return; }
        [branch] if (k + i == 21) return;
    }
    PUT(n[i])
    [forcecase] switch (i) { case 9: return; case 10: PUT(uint4(1, 2, 3, 4)) return; case 11: PUT(k.xxxx) break; default: break; }
    [branch] if (i > 14) { PUT(uint4(5, 5, 5, 5)) return; }
    PUT(uint4(6, 6, 6, k))
}
