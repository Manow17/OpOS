// stage vs
// models 4_0 4_1 5_0 5_1
// Places through matrices made of constants.
#include "world.hlsl"

struct Out { float4 p : SV_Position; float3 a : A; float4 b : B; };
Out main(Vertex v, uint k : SV_InstanceID) {
    float4x4 m = float4x4(f[0], f[1], f[2], f[3 + k]);
    Out r;
    r.p = mul(m, float4(v.p.xyz, 1));
    r.a = mul((float3x3)m, v.p.yzw) + g[k].xyz;
    r.b = mul(v.p, mul(m, float4x4(g[0], g[1], g[2], g[3])));
    return r;
}
