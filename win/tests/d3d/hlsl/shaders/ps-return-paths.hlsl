// stage ps
// models 5_0 5_1
// A pixel shader with storage that writes on some of its ways out.
#include "world.hlsl"

RWTexture2DArray<float4> u2a : register(u6);

float4 main(Pixel p) : SV_Target {
    uint2 k = p.at.xy; if (k.x < 2) return 1; [branch] if (k.y & 1) { u2a[uint3(k, 0)] = f[k.x]; if (k.x > 5) return f[k.y]; }
    u2a[uint3(k, 1)] = f[k.y] * k.x; return u2a[uint3(k, 2)] + 1;
}
