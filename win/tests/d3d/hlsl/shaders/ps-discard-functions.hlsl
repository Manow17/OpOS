// stage ps
// models 4_0 4_1 5_0 5_1
// discard and clip in functions, loops and switches, with what comes behind them.
#include "world.hlsl"

void drop(bool x) { if (x) discard; }
float keep(float v) { clip(v); return v + 1; }

float4 main(Pixel p) : SV_Target {
    int2 k = p.at.xy; float4 r = f[k.x + k.y]; drop(k.x == k.y); r.x = keep(k.x + 1);
    for (int j = 0; j < 3; j++) { if (k.x == j * 2 && k.y == 6) { discard; } r.y += j; }
    switch (k.y) { case 1: if (k.x == 5) discard; r.z = 1; break; case 2: r.z = 2; break; case 3: clip(k.x - 2); break; default: break; }
    clip(float2(k.x + 5, 7 - k.y)); if (k.x == 7) { r.w = 9; if (k.y == 7) return r; discard; } return r;
}
