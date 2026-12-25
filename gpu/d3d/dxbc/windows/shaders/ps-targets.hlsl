// stage ps
// models 4_0 4_1 5_0 5_1
// Targets of every type, some of them not whole.
#include "world.hlsl"

struct Out { float3 a : SV_Target0; int2 b : SV_Target1; uint c : SV_Target2; float4 d : SV_Target3; };
Out main(Pixel p) {
    uint2 k = p.at.xy;
    Out r;
    r.a = f[k.x].xyz; r.b = -n[k.y].xw; r.c = p.n.z + k.x; r.d = saturate(f[k.y]);
    [branch] if (k.x == k.y) r.d.yz = 7;
    return r;
}
