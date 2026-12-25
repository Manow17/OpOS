// stage cs
// models 5_0 5_1
// The same out of a struct, with other types, and a constant for the size of the group.
#include "world.hlsl"

#define SIZE 4
static const uint high = 2;
struct In { int2 a : SV_DispatchThreadID; uint2 b : SV_GroupID; };
RWByteAddressBuffer o : register(u0);

[numthreads(SIZE, SIZE / 2, 1)]
void main(In x, int k : SV_GroupIndex, uint3 c : SV_GroupThreadID) {
    o.Store4((x.b.x * 8 + k) * 16, uint4(x.a, c.xy));
}
