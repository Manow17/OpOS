// stage cs
// models 4_0 4_1 5_0 5_1
// Loops with break and continue, one in another.
#include "world.hlsl"
RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256;
    uint a = 0, b = 1, c = 0, d = 0;
    [loop] for (uint k = 0; k < i; k++) a += k * k;
    [loop] while (b < 1000) { b = b * 3 + i; if (b & 4) break; }
    [loop] for (k = 0; k < 20; k++) {
        if ((k ^ i) & 1) continue;
        if (k > i + 5) break;
        [loop] for (uint j = k; j < 9; j += 2) { if (j == i) continue; c += j; if (c > 60) break; }
        c ^= k;
    }
    [loop] do { d += 3; b--; } while (d < i * 4);
    PUT(uint4(a, b, c, d))
    float4 s = 0;
    [loop] for (k = 0; k < 16; k += 1 + (i & 3)) { s += f[k]; [branch] if (s.x > 4) { s.x -= 8; continue; } s.y += 0.5; }
    PUT(s)
    [unroll] for (k = 0; k < 3; k++) s += f[k + i & 15] * k;
    PUT(s)
    uint e = i; int turns = 0;
    [loop] while (true) { if (e == 1 || turns > 30) break; if (e & 1) e = e * 3 + 1; else e >>= 1; turns++; }
    PUT(uint4(e, turns, k, 0))
}
