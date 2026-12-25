// An amplification shader.
// run as_6_5
// only
struct P { uint k[4]; }; groupshared P a;

[numthreads(4, 1, 1)]
void main(uint i : SV_GroupIndex, uint g : SV_GroupID) { a.k[i] = g * 4 + i; GroupMemoryBarrierWithGroupSync(); DispatchMesh(2, 1, 1, a); }
