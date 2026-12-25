// stage ps
// models 4_0 4_1 5_0 5_1
// Inputs and tables read by an index from the pixel.
#include "world.hlsl"

struct Out { float4 a : SV_Target0; uint4 b : SV_Target1; };
Out main(Pixel p) {
    uint2 k = p.at.xy;
    float4 all[4] = { p.at, f[k.x], f[k.y], f[k.x + k.y] };
    Out r;
    r.a = all[k.x & 3] + all[k.y & 3][k.x >> 1 & 3];
    r.b = uint4(p.n[k.x & 3], n[k.y][k.x & 3], n[p.n.x & 15].x, k.x);
    return r;
}
