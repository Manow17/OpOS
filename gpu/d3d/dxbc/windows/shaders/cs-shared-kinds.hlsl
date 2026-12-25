// stage cs
// models 5_0 5_1
// Shared memory of single words, vectors and structures, and every barrier.
#include "world.hlsl"
RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

groupshared uint words[16];
groupshared float3 triples[8];
groupshared float4x4 all;
groupshared uint2 one;
[numthreads(4, 2, 1)]
void main(uint3 t : SV_DispatchThreadID, uint k : SV_GroupIndex, uint3 q : SV_GroupThreadID) {
    uint i = t.x + t.y * 8;
    at = i * 256;
    words[k] = i; words[15 - k] = n[i].x;
    triples[q.x + q.y * 4] = f[i].xyz;
    if (k < 4) all[k] = f[i];
    if (k == 5) one = n[i].zw;
    GroupMemoryBarrierWithGroupSync();
    PUT(uint4(words[(k + 1) & 7], words[8 + ((k * 3) & 7)], one))
    PUT(triples[(k + 2) & 7].zyxx)
    PUT(all[k & 3] + all[3 - (k & 3)].x)
    GroupMemoryBarrier();
    o.Store(8192 + i * 4, k);
    DeviceMemoryBarrier();
    AllMemoryBarrier();
    DeviceMemoryBarrierWithGroupSync();
    GroupMemoryBarrierWithGroupSync();
    triples[k].y = i;
    words[k] += 10;
    AllMemoryBarrierWithGroupSync();
    PUT(uint4(words[7 - k], triples[(k + 1) & 7]))
    PUT(uint4(o.Load(8192 + ((i & 8) | ((i + 1) & 3)) * 4), 0, 0, 0) & 0)
}
