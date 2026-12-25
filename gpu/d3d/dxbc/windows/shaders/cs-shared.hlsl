// stage cs
// models 4_0 4_1 5_0 5_1
// Memory shared by a group, each thread writing its own part.
#include "world.hlsl"
RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

struct Part { float4 a; uint b; };
groupshared Part part[8];
[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID, uint k : SV_GroupIndex) {
    at = i * 256;
    part[k].a = f[i]; part[k].b = i * i;
    GroupMemoryBarrierWithGroupSync();
    PUT(part[(k + 1) & 7].a + part[(k + 3) & 7].a)
    PUT(uint4(part[7 - k].b, part[0].b, part[k].b, 0))
    GroupMemoryBarrierWithGroupSync();
    part[k].a = part[k].a.wzyx; part[k].b += 5;
    GroupMemoryBarrierWithGroupSync();
    PUT(part[(k + 5) & 7].a)
    PUT(uint4(part[(k + 2) & 7].b, 1, 2, 3))
}
