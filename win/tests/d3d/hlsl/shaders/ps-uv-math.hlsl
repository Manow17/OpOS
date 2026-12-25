// stage ps
// models 4_0 4_1 5_0 5_1
// What pixel shaders often do with a place: tiles, circles, checks and lines.
#include "world.hlsl"

float4 main(Pixel p) : SV_Target {
    float2 u = floor(p.at.xy) * 0.25; float2 cell = floor(u), in_ = frac(u); float check = fmod(cell.x + cell.y, 2); float2 d = in_ - 0.5;
    float round_ = dot(d, d) < 0.125 ? 1 : 0; float line_ = any(in_ == 0); float3 c = lerp(float3(1, 0, 0), float3(0, 0.5, 1), check);
    c = round_ ? c.zyx : c; return float4(line_ > 0 ? 1 - c : c, check + round_ * 2);
}
