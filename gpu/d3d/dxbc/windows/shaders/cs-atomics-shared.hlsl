// stage cs
// models 5_0 5_1
// Atomic changes of memory shared by a group.
#include "world.hlsl"
RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

groupshared uint total[12];
groupshared int whole;
groupshared struct { int2 a; uint b; } own[8];
[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID, uint k : SV_GroupIndex) {
    at = i * 256;
    uint a, b, c, d, x = n[i].x, bit = 1u << i;
    int s, t, v = n[i].y;
    if (k == 0) { whole = -5; [loop] for (uint j = 0; j < 12; j++) total[j] = j * 0x01010101; }
    own[k].a = n[i].zw; own[k].b = n[i].x;
    GroupMemoryBarrierWithGroupSync();
    InterlockedAdd(total[0], x); InterlockedAnd(total[1], ~bit); InterlockedOr(total[2], bit); InterlockedXor(total[3], x);
    InterlockedMax(total[4], x); InterlockedMin(total[5], x); InterlockedCompareStore(total[6], 0x06060606, 9); InterlockedAdd(whole, v);
    InterlockedAdd(own[k].b, 7, a); InterlockedAnd(own[k].b, x, b); InterlockedOr(own[k].b, bit, c); InterlockedXor(own[k].b, 3, d); PUT(uint4(a, b, c, d))
    InterlockedMax(own[k].a.x, v, s); InterlockedMin(own[k].a.y, v, t); InterlockedExchange(own[k].b, x, a); InterlockedCompareExchange(own[k].b, x, i, b); PUT(uint4(s, t, a, b))
    InterlockedMax(own[k].b, x, a); InterlockedMin(own[k].b, 1000, b); InterlockedMax(own[k].a.y, -1); InterlockedMin(own[k].a.x, -2); PUT(uint4(a, b, 0, 0))
    GroupMemoryBarrierWithGroupSync();
    PUT(uint4(total[k], total[k + 4], whole, own[k].b))
    PUT(own[7 - k].a.xyxy)
}
