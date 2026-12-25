// stage ps
// models 5_0 5_1
// Storage that pixels touch in the order of their triangles.
#include "world.hlsl"

RasterizerOrderedStructuredBuffer<uint> many : register(u4);
RasterizerOrderedTexture2DArray<float4> layers : register(u6);
float4 main(Pixel p) : SV_Target {
    uint2 k = p.at.xy;
    many[k.x + k.y * 8] = many[k.x + k.y * 8] * 3 + k.x;
    layers[uint3(k, 0)] = layers[uint3(k, 0)].yxwz;
    return k.xyxy;
}
