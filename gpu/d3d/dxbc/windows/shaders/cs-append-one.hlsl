// stage cs
// models 5_0 5_1
// Appending by one thread, in order, past the end too.
#include "world.hlsl"
RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

AppendStructuredBuffer<uint> ua : register(u4);
[numthreads(1, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    [branch] if (i == 0) { [loop] for (uint k = 0; k < 70; k++) ua.Append(k * k + 1); }
    o.Store(i * 4, i + 1);
}
