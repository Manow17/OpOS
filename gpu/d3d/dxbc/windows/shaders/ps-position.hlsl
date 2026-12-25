// stage ps
// models 4_0 4_1 5_0 5_1
// The place of a pixel, all four numbers of it.
#include "world.hlsl"

struct Out { float4 a : SV_Target0; int4 b : SV_Target1; float4 c : SV_Target2; };
Out main(Pixel p) {
    Out r;
    r.a = p.at;
    r.b = int4(p.at.xy, p.at.xy - 4);
    r.c = t2.Load(int3(p.at.xy, 0)) * p.at.w + f[(uint)p.at.x + (uint)p.at.y];
    return r;
}
