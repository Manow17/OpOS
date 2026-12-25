// stage ps
// models 4_0 4_1 5_0 5_1
// Loads from every kind of texture by the place of the pixel.
#include "world.hlsl"

struct Out { float4 a : SV_Target0; float4 b : SV_Target1; int4 c : SV_Target2; uint4 d : SV_Target3; };

Out main(Pixel p) {
    uint2 k = p.at.xy; Out o; o.a = t2[k] + t2a[uint3(k, 1)]; o.b = t3.Load(int4(k & 3, k.x & 1, 0)); o.b.w = t1[k.x + k.y]; o.c = ti[k];
    o.d = tu.Load(int3(k, 0)); o.d.x += tbu[k.x].y; return o;
}
