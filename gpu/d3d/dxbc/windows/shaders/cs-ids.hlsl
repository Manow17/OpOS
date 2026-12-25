// stage cs
// models 4_0 4_1 5_0 5_1
// Which thread of which group.
#include "world.hlsl"
RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(4, 2, 2)]
void main(uint3 t : SV_DispatchThreadID, uint3 g3 : SV_GroupID, uint3 q : SV_GroupThreadID, uint k : SV_GroupIndex) {
    at = (g3.x * 16 + k) * 256;
    PUT(uint4(t, k))
    PUT(uint4(g3, 0))
    PUT(uint4(q, q.x + q.y * 4 + q.z * 8 == k))
    PUT(uint4(t.zyx - q, g3.x ? 7 : 9))
}
