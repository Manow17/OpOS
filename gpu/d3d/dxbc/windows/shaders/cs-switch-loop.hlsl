// stage cs
// models 4_0 4_1 5_0 5_1
// Switches in loops and loops in switches; break and continue find the right one.
#include "world.hlsl"
RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256;
    uint a = i, b = 0, c = 0, k;
    [loop] for (k = 0; k < 10; k++) {
        bool next = false;
        [forcecase] switch ((k + i) & 7) {
            case 0: a += 1; next = true; break;
            case 1: a *= 3; break;
            case 2: if (k > 5) { b += 100; next = true; break; } b++; break;
            case 3: [loop] for (uint j = 0; j < 4; j++) { if (j == (i & 3)) break; a += j; } break;
            case 4: case 5: b ^= k; break;
            default: a -= 2; break;
        }
        if (next) continue;
        c += a & 15;
        if (c > 70) break;
    }
    [forcecase] switch (i >> 2) {
        case 0: [loop] while (c > 9) c -= 7; break;
        case 1: [loop] while (c < 90) { c += 11; if (c & 1) continue; c++; } break;
        case 3: c = 0; break;
    }
    PUT(uint4(a, b, c, k))
}
