// stage ps
// models 4_0 4_1 5_0 5_1
// Pixels thrown away; their neighbours still see them in derivatives.
#include "world.hlsl"

struct Out { float4 a : SV_Target0; int4 b : SV_Target1; };
Out main(Pixel p) {
    int2 k = p.at.xy;
    float x = k.x * k.x + k.y * 8;
    if ((k.x ^ k.y) % 3 == 1) discard;
    clip(f[k.x + k.y].xyz + 1.5);
    Out r;
    x += k.x * 2;
    r.a = float4(ddx(x), ddy(x), x, 1);
    [branch] if (k.y == 5) { if (k.x > 3) discard; r.a.w = 2; }
    [loop] for (int j = 0; j < 4; j++) { if (k.x * j == 14) discard; r.a.w += j; }
    r.b = int4(k, k.yx * 3);
    clip(k.x == 7 && k.y == 7 ? -1 : 1);
    return r;
}
