// stage cs
// models 5_0 5_1
// Atomic changes whose old value nobody asks for: many threads, one place.
#include "world.hlsl"
RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

RWStructuredBuffer<uint4> us : register(u1);
RWTexture2D<uint> u2 : register(u2);
RWBuffer<int> ub : register(u3);
[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    uint bit = 1u << i, k = i & 1;
    int s = (int)i * 1000 - 7000;
    o.InterlockedAdd(0, i); o.InterlockedOr(4, bit); o.InterlockedXor(8, bit * 5); o.InterlockedMax(12, i * 9);
    o.InterlockedMin(16, i); o.InterlockedAnd(20, ~bit); o.InterlockedCompareStore(24 + i * 4, 0, i + 1);
    o.InterlockedAdd(16384 + i * 4, 1); // past the end
    InterlockedAdd(us[k].x, i); InterlockedAnd(us[k].y, ~bit); InterlockedOr(us[k].z, bit); InterlockedXor(us[k].w, bit);
    InterlockedMax(us[2 + k].x, i * 100); InterlockedMin(us[2 + k].y, i * 100); InterlockedCompareStore(us[8 + i].z, us[8 + i].z & bit, 77);
    InterlockedAdd(us[64 + i].x, 1);
    uint2 t = uint2(k, i >> 3);
    InterlockedAdd(u2[t], i); InterlockedAnd(u2[t + 2], ~bit); InterlockedOr(u2[t + 4], bit); InterlockedXor(u2[t + 6], bit);
    InterlockedMax(u2[t + 8], i * 3); InterlockedMin(u2[t + 10], i * 3); InterlockedCompareStore(u2[uint2(i, 15)], 0, 5);
    InterlockedAdd(ub[k], s); InterlockedMax(ub[2 + k], s); InterlockedMin(ub[4 + k], s); InterlockedXor(ub[6], s);
    InterlockedOr(ub[7], s); InterlockedAnd(ub[8], s); InterlockedCompareStore(ub[16 + i], i, -1);
    InterlockedAdd(ub[64 + i], 1);
}
