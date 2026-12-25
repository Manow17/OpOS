// stage cs
// models 4_0 4_1 5_0 5_1
// Values that stay the same in one way and change in the other, through many joins.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; uint a = i, b = 1, c = 2, d = 3;
    [loop] for (uint k = 0; k < 4; k++) {
        if (a & 1) { uint t = b; b = c; c = t; } else { d += b; if (d > 5) { d -= 5; a ^= 1; } } if (k == i) { a += 3; continue; } a >>= 1;
    }
    PUT(uint4(a, b, c, d)) [loop] while (a < 20) { uint e = a; a = a * 2 + 1; if (e == 7) { a = 30; break; } b = e; } PUT(uint4(a, b, c, d))
    float2 p = f[i].xy; [branch] if (p.x > 0) { [branch] if (p.y > 0) p = p.yx; } else p.y = p.x; PUT(p.xyxy)
}
