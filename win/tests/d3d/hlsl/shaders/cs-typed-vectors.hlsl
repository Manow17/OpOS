// stage cs
// models 5_0 5_1
// A texture of vectors that is written whole.
#include "world.hlsl"

RWTexture2DArray<float4> u2a : register(u6);
RWStructuredBuffer<uint4> us : register(u1);
void put(uint3 at, float4 v) { u2a[at] = v.wzyx; }

[numthreads(4, 2, 3)]
void main(uint3 i : SV_DispatchThreadID) {
    u2a[i] = float4(i, 1); put(uint3(i.xy + uint2(0, 2), i.z), f[i.x + i.y]); u2a[uint3(i.xy + uint2(0, 4), 2 - i.z)] = n[i.x] & 7;
    us[i.x + i.y * 8 + i.z * 16].xz = uint2(i.x, 5); us[i.x + i.y * 8 + i.z * 16].yw += i.zz;
}
