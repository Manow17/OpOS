// stage ps
// models 4_1 5_0 5_1
// samples 4
// An input for each sample makes the shader run for each sample.
#include "world.hlsl"

struct Out { float4 d : SV_Target0; float4 a : SV_Target1; float4 at : SV_Target2; };
Out main(Pixel p) {
    Out r;
    r.d = p.d; r.a = p.a + p.c; r.at = p.at;
    return r;
}
