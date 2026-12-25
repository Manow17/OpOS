// stage cs
// models 5_0 5_1
// Appending and consuming in branches, with sums that do not hang on the order.
#include "world.hlsl"

AppendStructuredBuffer<uint> ua : register(u4);
ConsumeStructuredBuffer<uint> uc : register(u5);
RWByteAddressBuffer o : register(u0);

[numthreads(1, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    if (i) return; for (uint k = 0; k < 5; k++) if (k != 2) ua.Append(k * 10); uint a = uc.Consume(), b = uc.Consume(); o.Store2(0, uint2(a, b));
    ua.Append(a + b);
}
