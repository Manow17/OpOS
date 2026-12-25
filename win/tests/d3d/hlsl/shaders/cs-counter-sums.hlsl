// stage cs
// models 5_0 5_1
// The counters of storage: what comes back is put together so that the order does not count.
#include "world.hlsl"

RWStructuredBuffer<uint4> us : register(u1);
RWByteAddressBuffer o : register(u0);

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    uint a = us.IncrementCounter(); uint was; o.InterlockedAdd(0, a, was); o.InterlockedXor(4, a * a, was); us[a] = 5; uint c, s;
    us.GetDimensions(c, s); o.Store2(16 + i * 8, uint2(c, s));
}
