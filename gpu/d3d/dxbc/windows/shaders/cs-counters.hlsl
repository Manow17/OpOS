// stage cs
// models 5_0 5_1
// The counter of a structured buffer, counting up.
#include "world.hlsl"
RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

RWStructuredBuffer<uint4> us : register(u1);
[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    uint a = us.IncrementCounter(); // 5 to 20, in any order
    o.InterlockedAdd(0, a); o.InterlockedOr(4, 1u << a);
    us[a] = 99;
}
