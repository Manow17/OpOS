// stage cs
// models 5_0 5_1
// Consuming; the sum of what was there is the same in any order.
#include "world.hlsl"
RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

ConsumeStructuredBuffer<uint> uc : register(u5);
[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    [loop] for (uint k = 0; k < 1 + (i & 1); k++) { // whoever gets it does the same with it
        uint a = uc.Consume();
        o.InterlockedAdd(0, a); o.InterlockedXor(4, a); o.InterlockedAdd(8, 1); o.InterlockedAdd(12, a >> 1);
    }
}
