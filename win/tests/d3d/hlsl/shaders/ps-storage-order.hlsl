// stage ps
// models 5_0 5_1
// What a pixel writes to storage before and behind a discard, and in branches.
#include "world.hlsl"

RWTexture2DArray<float4> u2a : register(u6);
RWTexture3D<float> u3 : register(u7);

float4 main(Pixel p) : SV_Target {
    uint2 k = p.at.xy; u2a[uint3(k, 0)] = f[k.x]; if (k.x == 2) discard; u2a[uint3(k, 1)] = f[k.y] * 2;
    [branch] if (k.y & 1) { u2a[uint3(k, 2)] = 3; } else if (k.x > 4) u2a[uint3(k, 2)] = float4(k, 1, 2); if (k.y < 4) u3[uint3(k, 1)] += k.x;
    return 1;
}
