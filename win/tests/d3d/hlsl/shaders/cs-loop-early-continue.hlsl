// stage cs
// models 4_0 4_1 5_0 5_1
// Loops whose bodies are mostly skipped, and that carry values over the skipping.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; uint s = 0, last = 9;
    [loop] for (uint k = 0; k < 16; k++) {
        int v = n[(k + i) & 15].x; if (v < 0) continue; if (v & 1) { last = k; continue; } if (v > 1000 && k > 8) break; s = s * 7 + k + last;
    }
    PUT(uint4(s, last, k, 0)) float4 m = -100; uint where_ = 0;
    [loop] for (k = 0; k < 16; k++) {
        if (all(f[k] <= m)) continue; [branch] if (f[k].x > m.x) { m.x = f[k].x; where_ = k; if (k > i) continue; } m.y = max(m.y, f[k].y);
    }
    PUT(m) PUT(where_)
}
