// stage ps
// models 4_0 4_1 5_0 5_1
// Neighbours that take different ways and stop at different times.
#include "world.hlsl"

struct Out { float4 a : SV_Target0; uint4 b : SV_Target1; };
Out main(Pixel p) {
    uint2 k = p.at.xy;
    uint a = 0, j;
    Out r;
    [loop] for (j = 0; j < k.x + 1; j++) { [branch] if ((j ^ k.y) & 1) continue; a += j * k.y + 1; if (a > 20) break; }
    [forcecase] switch (k.x & 3) { case 0: a += 100; break; case 1: a ^= 9; break; default: if (k.y & 1) break; a *= 2; break; }
    r.b = uint4(a, j, k);
    r.a = 0;
    [branch] if (k.y > 5) return r;
    r.a = f[k.x + k.y];
    [branch] if (k.x > 5) { r.a = -r.a; return r; }
    r.a.x += 0.5;
    return r;
}
