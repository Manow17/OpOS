// stage cs
// models 5_0 5_1
// Every atomic operation on groupshared uints and ints; only what does not hang on the order is written.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

groupshared uint u[8];
groupshared int s[4];

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID, uint gi : SV_GroupIndex, uint3 gid : SV_GroupID) {
    at = i * 256;
    if (gi == 0) {
        u[0] = 100; u[1] = 0xffffffff; u[2] = 0; u[3] = 0; u[4] = 0xffffffff; u[5] = 3; u[6] = 7; u[7] = 0; s[0] = 5; s[1] = -5; s[2] = 0; s[3] = 0;
    }
    GroupMemoryBarrierWithGroupSync(); InterlockedAdd(u[0], i + 1); InterlockedAnd(u[1], ~(1u << gi)); InterlockedOr(u[2], 1u << gi);
    InterlockedXor(u[3], i * 3); InterlockedMin(u[4], i * 7 + 3); InterlockedMax(u[5], i * 7 + 3); InterlockedMin(s[0], n[i].x >> 8);
    InterlockedMax(s[1], n[i].x >> 8); InterlockedAdd(s[2], -(int)i); uint was; InterlockedCompareExchange(u[6], 7, 9, was);
    InterlockedCompareStore(u[7], 0, 1); InterlockedAdd(s[3], was >= 7 ? 1 : 0); GroupMemoryBarrierWithGroupSync(); PUT(uint4(u[0], u[1], u[2], u[3]))
    PUT(uint4(u[4], u[5], u[6], u[7])) PUT(int4(s[0], s[1], s[2], s[3]))
}
