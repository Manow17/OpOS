// stage cs
// models 5_0 5_1
// Atomics on typed and structured storage, with places that are worked out.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
RWStructuredBuffer<uint4> us : register(u1);
RWTexture2D<uint> u2 : register(u2);
RWBuffer<int> ub : register(u3);

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    uint a, c; int b; InterlockedAdd(us[i][1], i, a); InterlockedXor(us[i + 16].w, 0xff); InterlockedMax(u2[uint2(i, 3)], i * 20, c);
    InterlockedOr(u2[uint2(i, i & 3) + uint2(0, 4)], 0x100); InterlockedMin(ub[i * 2], -5, b); o.Store4(i * 16, uint4(a, b, c, 1));
    InterlockedExchange(ub[i * 2 + 1], 1.75, b); o.Store(i * 16 + 256, b); InterlockedCompareExchange(us[i + 32].x, us[i + 32].x, 5, a);
    o.Store(i * 16 + 260, a);
}
