// stage ps
// models 4_0 4_1 5_0 5_1
// A shader made of many small functions, as people write them.
#include "world.hlsl"

struct Light { float3 dir; float3 colour; };
static const Light lights[3] = { { 0, 0, 1, 1, 0.5, 0.25 }, { 1, 0, 0, 0.5, 0.5, 0.5 }, { 0, 1, 0, 0.25, 1, 2 } };
float3 lit_(Light l, float3 v) { return saturate(dot(l.dir, v)) * l.colour; }

float3 all_(float3 v, uint k) {
    float3 r = 0.125; for (uint j = 0; j < 3; j++) { if (j == k) continue; r += lit_(lights[j], v); } return r;
}
float3 tone(float3 c) { return c.x > 1 ? c * 0.5 : c; }

float4 main(Pixel p) : SV_Target {
    uint2 k = p.at.xy; float3 v = f[k.x + k.y].xyz * 0.25; return float4(tone(all_(v, k.x & 3)), 1);
}
