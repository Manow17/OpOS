// stage ps
// models 4_0 4_1 5_0 5_1
// Results in a struct with an array and a member struct, and beside them a parameter.
#include "world.hlsl"

struct In { float4 x : SV_Target1; float2 y : SV_Target2; };
struct Out { float4 a : SV_Target0; In q; };

Out main(Pixel p, out float4 last : SV_Target3) {
    uint2 k = p.at.xy; Out o; o.a = f[k.x]; o.q.x = o.a.wzyx * k.y; o.q.y = k; last = float4(n[k.x & 15].xy & 255, o.q.y); return o;
}
