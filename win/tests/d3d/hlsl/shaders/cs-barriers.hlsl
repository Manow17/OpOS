// stage cs
// models 5_0 5_1
// Every barrier there is.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

globallycoherent RWStructuredBuffer<uint4> us : register(u1);
groupshared uint a[8];

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID, uint gi : SV_GroupIndex, uint3 gid : SV_GroupID) {
    at = i * 256; a[gi] = i; GroupMemoryBarrier(); GroupMemoryBarrierWithGroupSync(); PUT(a[gi ^ 3])
    us[i] = i; DeviceMemoryBarrier(); DeviceMemoryBarrierWithGroupSync(); PUT(us[i ^ 1])
    us[i].y = 9; AllMemoryBarrier(); AllMemoryBarrierWithGroupSync(); PUT(us[i ^ 2])
}
