// stage ps
// models 5_0 5_1
// Storage written from pixels, each its own place.
#include "world.hlsl"

AppendStructuredBuffer<uint> ua : register(u4);
ConsumeStructuredBuffer<uint> uc : register(u5);
RWTexture2DArray<float4> u2a : register(u6);
RWTexture3D<float> u3 : register(u7);
float4 main(Pixel p) : SV_Target {
    uint2 k = p.at.xy;
    float4 old = u2a[uint3(k, 1)];
    u2a[uint3(k, 1)] = f[k.x + k.y] + old.wzyx;
    if (k.y < 4) u3[uint3(k, 2)] = k.x * 0.5;
    [branch] if (k.x == 3) ua.Append(1234);
    [branch] if (k.x == 4 && k.y == 4) old.x += uc.Consume() & 0xffff;
    return old + u3[uint3(k & 3, 0)];
}
