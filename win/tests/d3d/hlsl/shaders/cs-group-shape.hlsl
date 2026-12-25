// stage cs
// models 5_0 5_1
// A group with two dimensions sharing a table of rows.
#include "world.hlsl"

groupshared float rows[4][2];
RWByteAddressBuffer o : register(u0);

[numthreads(4, 2, 1)]
void main(uint3 t : SV_GroupThreadID, uint3 g_ : SV_GroupID, uint k : SV_GroupIndex) {
    rows[t.x][t.y] = f[k + g_.x * 8].x; GroupMemoryBarrierWithGroupSync(); float s = 0; for (uint j = 0; j < 4; j++) s += rows[j][t.y] * (j + 1);
    o.Store2((k + g_.x * 8) * 8, asuint(float2(s, rows[3 - t.x][1 - t.y])));
}
