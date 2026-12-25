// stage cs
// models 5_0 5_1
// A writable structured buffer whose elements are structs with arrays, written with an index.
#include "world.hlsl"

struct S { int a[3]; float2 b; uint c; float2 d; };
RWStructuredBuffer<uint4> us : register(u1);
RWByteAddressBuffer o : register(u0);
groupshared S g_[8];

[numthreads(8, 1, 1)]
void main(uint i : SV_GroupIndex, uint3 q : SV_GroupID) {
    S s = (S)i; s.a[1] = 5; s.b.y = f[i].x; g_[i] = s; GroupMemoryBarrierWithGroupSync(); S t = g_[i ^ 1]; t.d = g_[(i + 1) & 7].b.yx;
    us[q.x * 16 + i * 2] = uint4(t.a[0], t.a[1], t.a[2], t.c); us[q.x * 16 + i * 2 + 1] = asuint(float4(t.b, t.d)); g_[i].a[i % 3] = 77;
    GroupMemoryBarrierWithGroupSync(); o.Store4((q.x * 8 + i) * 16, uint4(g_[i].a[0], g_[i].a[1], g_[i].a[2], g_[i].a[i % 3]));
}
