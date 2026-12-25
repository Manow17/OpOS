// stage cs
// models 5_0 5_1
// Storage textures and buffers, in and out of bounds.
#include "world.hlsl"
RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

RWTexture2D<uint> u2 : register(u2);
RWBuffer<int> ub : register(u3);
RWTexture2DArray<float4> u2a : register(u6);
RWTexture3D<float> u3 : register(u7);
[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256;
    PUT(uint4(u2[uint2(i, 2)], u2[uint2(i + 8, 3)], ub[i], ub[i + 56]))
    PUT(float4(u3[uint3(i & 7, 1, i >> 3)], u3[uint3(i, 2, 3)], u3[uint3(0, i, 0)], u3[uint3(1, 1, i)]))
    PUT(u2a[uint3(i & 7, i >> 1, 2)])
    PUT(u2a[uint3(1, 2, i)].wzyx)
    u2[uint2(i, 8 + (i & 7))] = n[i].x;
    u2[uint2(i + 8, 5)] = i;
    ub[i + 40] = n[i].y;
    ub[100 + i] = 1;
    u2a[uint3(i & 7, 3 + (i >> 3), 1)] = f[i];
    u2a[uint3(i, 0, 3)] = 1;
    u3[uint3(i & 7, 3, i >> 3)] = f[i].x;
}
