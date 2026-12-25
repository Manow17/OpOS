// stage cs
// models 5_0 5_1
// Reading, writing and changing typed storage with every operator. Between a write and a read of the same place stands a barrier: WARP may turn them round without.
#include "world.hlsl"

RWBuffer<int> ub : register(u3);
RWTexture2D<uint> u2 : register(u2);
RWTexture3D<float> u3 : register(u7);
RWByteAddressBuffer o : register(u0);

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    ub[i] += i * 3; DeviceMemoryBarrier(); ub[i] *= 2; int a = ub[i + 16]++; int b = ub[i + 32]--; ub[i + 48] <<= 1; uint2 p = uint2(i, i >> 1);
    u2[p] = 7.75; DeviceMemoryBarrier(); u2[p] |= i << 4; DeviceMemoryBarrier(); u2[p.yx + 8] = u2[p] + 1; uint3 q = uint3(i & 7, i >> 3, 1);
    u3[q] = f[i].x; DeviceMemoryBarrier(); u3[q] += 0.5; DeviceMemoryBarrier(); u3[uint3(i & 7, i >> 3, 2)] = u3[q] * 2;
    float c = u3[uint3(i & 7, i >> 3, 3)] = i * 0.25; DeviceMemoryBarrier(); o.Store4(i * 16, uint4(a, b, u2[p], asuint(c)));
}
