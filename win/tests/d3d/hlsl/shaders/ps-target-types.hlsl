// stage ps
// models 4_0 4_1 5_0 5_1
// Targets of whole numbers of both kinds and of few parts.
#include "world.hlsl"

struct Out { int a : SV_Target0; uint3 b : SV_Target1; float2 c : SV_Target2; int4 d : SV_Target3; };

Out main(Pixel p) {
    int2 k = p.at.xy; Out o; o.a = -k.x; o.b = uint3(k, 7) * 3; o.c = k * 0.5; o.d = int4(k - 4, ~k); return o;
}
