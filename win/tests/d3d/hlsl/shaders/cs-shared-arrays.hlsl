// stage cs
// models 5_0 5_1
// Groupshared arrays of scalars, vectors and matrices, indexed by what another thread wrote.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

groupshared uint a[8];
groupshared float4 b[8];
groupshared float2x2 c[4];
groupshared bool d[8];
groupshared uint sum;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID, uint gi : SV_GroupIndex, uint3 gid : SV_GroupID) {
    at = i * 256; a[gi] = (i * 5) & 7; b[gi] = f[i]; d[gi] = i & 1; if (gi < 4) c[gi] = (float2x2)f[15 - i]; if (gi == 0) sum = 0;
    GroupMemoryBarrierWithGroupSync(); PUT(uint4(a[gi], a[a[gi]], a[7 - gi], d[a[gi]])) PUT(b[a[gi]]) PUT(b[gi ^ 1].wzyx) PUT((float4)c[gi & 3])
    PUT(c[a[gi] & 3][gi & 1].xyxy) InterlockedAdd(sum, a[gi]); GroupMemoryBarrierWithGroupSync(); PUT(sum)
    b[gi].yz = gi; b[gi][3] += 1; GroupMemoryBarrierWithGroupSync(); PUT(b[(gi + 3) & 7])
}
