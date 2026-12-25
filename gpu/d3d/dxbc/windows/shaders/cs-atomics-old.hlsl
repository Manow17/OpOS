// stage cs
// models 5_0 5_1
// Atomic changes that give the old value: each thread its own places.
#include "world.hlsl"
RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

RWStructuredBuffer<uint4> us : register(u1);
RWTexture2D<uint> u2 : register(u2);
RWBuffer<int> ub : register(u3);
[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256;
    uint a, b, c, d, x = n[i].x, y = n[i].y, m = 8192 + i * 64;
    int s, t, v = n[i].z;
    o.Store4(m, n[15 - i]); o.Store4(m + 16, n[15 - i].wzyx);
    o.InterlockedAdd(m, x, a); o.InterlockedAnd(m + 4, y, b); o.InterlockedOr(m + 8, x, c); o.InterlockedXor(m + 12, y, d); PUT(uint4(a, b, c, d))
    o.InterlockedMax(m + 16, x, a); o.InterlockedMin(m + 20, y, b); o.InterlockedExchange(m + 24, x, c); o.InterlockedCompareExchange(m + 28, n[15 - i].x, i, d); PUT(uint4(a, b, c, d))
    o.InterlockedCompareExchange(m + 28, 12345, 1, a); o.InterlockedAdd(20000 + i, 1, b); PUT(uint4(a, 0, 0, 0))
    InterlockedAdd(us[i].x, x, a); InterlockedAnd(us[i].y, y, b); InterlockedOr(us[i].z, x, c); InterlockedXor(us[i].w, y, d); PUT(uint4(a, b, c, d))
    InterlockedMax(us[i + 16].x, x, a); InterlockedMin(us[i + 16].y, y, b); InterlockedExchange(us[i + 16].z, x, c); InterlockedCompareExchange(us[i + 16].w, us[i + 16].w, i, d); PUT(uint4(a, b, c, d))
    uint2 p = uint2(i, 0);
    InterlockedAdd(u2[p], x, a); InterlockedAnd(u2[p + uint2(0, 1)], y, b); InterlockedOr(u2[p + uint2(0, 2)], x, c); InterlockedXor(u2[p + uint2(0, 3)], y, d); PUT(uint4(a, b, c, d))
    InterlockedMax(u2[p + uint2(0, 4)], x, a); InterlockedMin(u2[p + uint2(0, 5)], y, b); InterlockedExchange(u2[p + uint2(0, 6)], x, c); InterlockedCompareExchange(u2[p + uint2(0, 7)], 0, i, d); PUT(uint4(a, b, c, d))
    InterlockedMax(ub[i], v, s); InterlockedMin(ub[i + 16], v, t); PUT(int4(s, t, 0, 0))
    InterlockedExchange(ub[i + 32], v, s); InterlockedCompareExchange(ub[i + 48], ub[i + 48], v, t); PUT(int4(s, t, 0, 0))
}
