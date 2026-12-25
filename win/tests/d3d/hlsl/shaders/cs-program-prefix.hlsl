// stage cs
// models 5_0 5_1
// Sums over a group in rounds with barriers.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

groupshared uint t[8];

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID, uint gi : SV_GroupIndex, uint3 gid : SV_GroupID) {
    at = i * 256; t[gi] = (uint)n[i].x & 0xff; uint own_ = t[gi]; GroupMemoryBarrierWithGroupSync();
    [unroll] for (uint s = 1; s < 8; s <<= 1) {
        uint a = gi >= s ? t[gi - s] : 0, b = t[gi]; GroupMemoryBarrierWithGroupSync(); t[gi] = a + b; GroupMemoryBarrierWithGroupSync();
    }
    PUT(uint4(t[gi], t[7], own_, 0))
}
