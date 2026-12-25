// stage cs
// models 5_0 5_1
// Appending a value that all threads share.
#include "world.hlsl"
RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

AppendStructuredBuffer<uint> ua : register(u4);
[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    ua.Append(n[3].y);
    o.Store(i * 4, i + 1);
}
