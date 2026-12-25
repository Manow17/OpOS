// stage ps
// models 5_0 5_1
// Tests before the shader runs, whose depth then stays.
#include "world.hlsl"

RWStructuredBuffer<uint> many : register(u4);
[earlydepthstencil]
float4 main(Pixel p) : SV_Target {
    InterlockedAdd(many[(uint)p.at.x], 1);
    if (p.at.y > 6) discard;
    return p.at.xyxy;
}
