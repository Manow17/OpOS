// stage cs
// models 5_0 5_1
// The counter of a structured buffer, down only.
#include "world.hlsl"
RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

RWStructuredBuffer<uint4> us : register(u1);
[numthreads(4, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    [branch] if (i < 5) {
        uint a = us.DecrementCounter(); // 4 to 0, in any order
        o.InterlockedAdd(0, a + 100); o.InterlockedOr(4, 1u << a);
        us[a].y = 5;
    }
}
