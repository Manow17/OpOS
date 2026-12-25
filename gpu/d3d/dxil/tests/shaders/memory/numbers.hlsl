// A thread's four numbers, in groups along all three axes.
// run cs_6_1
// groups 2 2 2
// out u0:3072
RWByteAddressBuffer O : register(u0);

[numthreads(3, 2, 4)]
void main(uint3 g : SV_GroupID, uint3 l : SV_GroupThreadID, uint i : SV_GroupIndex, uint3 d : SV_DispatchThreadID) {
    uint at = ((g.z * 2 + g.y) * 2 + g.x) * 24 + i;
    O.Store4(at * 16, uint4(g.x | g.y << 8 | g.z << 16, l.x | l.y << 8 | l.z << 16, d.x | d.y << 8 | d.z << 16, i));
}
