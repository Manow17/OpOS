// stage cs
// models 4_0 4_1 5_0 5_1
// The numbers of threads and groups, in a group of three sizes.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);

[numthreads(4, 2, 3)]
void main(uint3 a : SV_DispatchThreadID, uint3 b : SV_GroupID, uint3 c : SV_GroupThreadID, uint d : SV_GroupIndex) {
    uint at = (b.x * 24 + d) * 32; o.Store4(at, uint4(a, d)); o.Store4(at + 16, uint4(b.x, c));
}
