// stage ps
// models 4_1 5_0 5_1
// samples 4
// The number of the sample.
#include "world.hlsl"

struct Out { uint4 n : SV_Target0; float4 a : SV_Target1; };
Out main(Pixel p, uint k : SV_SampleIndex) {
    Out r;
    r.n = uint4(k, k * k, p.n.x, 1u << k);
    r.a = tm.Load(int2(p.at.xy), k) + f[k];
    return r;
}
