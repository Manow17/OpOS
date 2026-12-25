// stage ps
// models 4_0 4_1 5_0 5_1
// Derivatives beside branches: those of the values before them, taken inside with [flatten], and behind them.
#include "world.hlsl"

float4 main(Pixel p) : SV_Target {
    float2 k = floor(p.at.xy); float x = k.x * k.x + k.y * 3; float d = ddx(x); float4 r = 0; [branch] if (k.x > 3) { r.x = d; r.y = x * 2; }
    else r.xy = f[(uint)k.y].xy; [flatten] if (k.y > 2) r.z = ddy(x * k.y); else r.z = ddx(k.x * k.y); r.w = ddx(r.y > 100 ? 1 : 2);
    if (k.x > 5) r.w += d; return r;
}
