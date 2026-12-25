// stage cs
// models 5_0 5_1
// Loads that also tell whether the memory is there; it is.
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
    uint s, all = 0, k = 0;
#define SEEN all |= CheckAccessFullyMapped(s) ? 1u << k : 0; k++;
    PUT(t2.Load(int3(i, 1, 0), int2(0, 0), s)) SEEN
    PUT(t2a.Load(int4(i & 7, 1, 2, 0), int2(-1, 1), s)) SEEN
    PUT(t3.Load(int4(i & 7, 1, 2, 0), 0, s)) SEEN
    PUT(tb.Load(i, s)) SEEN
    PUT(tm.Load(int2(i & 7, 2), 1, int2(0, 0), s)) SEEN
    PUT(ts.Load(i, s).a) SEEN
    PUT(tr.Load4(i * 16, s)) SEEN
    PUT(uint4(tr.Load(i * 4, s), 0, 0, 0)) SEEN
    PUT(us.Load(i, s)) SEEN
    o.Store2(8192 + i * 8, n[i].xw);
    PUT(uint4(o.Load2(8192 + i * 8, s), 0, 0)) SEEN
    PUT(uint4(u2.Load(uint2(i, 3), s), 0, 0, 0)) SEEN
    PUT(uint4(ub.Load(i, s), 0, 0, 0)) SEEN
    PUT(tma.Load(int3(i & 7, 2, 1), 2, int2(0, 0), s)) SEEN
    PUT(uint4(all, k, CheckAccessFullyMapped(s), 0))
}
