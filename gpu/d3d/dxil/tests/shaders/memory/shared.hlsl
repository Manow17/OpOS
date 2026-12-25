// Memory of a group: every thread writes, all wait, every thread reads others'.
// run cs_6_0 -O0 | cs_6_6
// groups 2 2 1
// out u0:1024
struct Pair { float a; uint2 b; };
groupshared uint words[64];
groupshared Pair pairs[16];
groupshared float3 one;
RWByteAddressBuffer O : register(u0);

[numthreads(4, 4, 1)]
void main(uint3 g : SV_GroupID, uint3 l : SV_GroupThreadID, uint i : SV_GroupIndex, uint3 d : SV_DispatchThreadID) {
    for (uint k = 0; k < 4; k++) words[i * 4 + k] = d.x * 1000 + d.y * 10 + k;
    pairs[i].a = float(i) * 0.5; pairs[i].b = l.yx;
    if (i == 5) one = float3(g.x, 2.5, g.y);
    GroupMemoryBarrierWithGroupSync();
    uint j = 15 - i;
    uint at = ((g.y * 2 + g.x) * 16 + i) * 16;
    O.Store4(at, uint4(words[j * 4 + (i & 3)], asuint(pairs[j].a), pairs[j].b.x * 16 + pairs[(i + 3) & 15].b.y, asuint(one[i % 3])));
}
