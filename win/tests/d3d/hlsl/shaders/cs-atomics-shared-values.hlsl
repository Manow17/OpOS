// stage cs
// models 5_0 5_1
// What atomics give back, folded so that the order of the threads does not count.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

groupshared uint a, b;
groupshared int c;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID, uint gi : SV_GroupIndex, uint3 gid : SV_GroupID) {
    at = i * 256; if (gi == 0) { a = 0; b = 0; c = 100; } GroupMemoryBarrierWithGroupSync(); uint x; InterlockedAdd(a, 1, x);
    InterlockedAdd(b, x * x); int y; InterlockedAdd(c, -2, y); GroupMemoryBarrierWithGroupSync(); InterlockedOr(a, 1u << (x + 8));
    InterlockedAdd(b, y); GroupMemoryBarrierWithGroupSync(); PUT(uint4(a, b, c, 0))
}
