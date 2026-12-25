// stage cs
// models 5_0 5_1
// Writing whole structs, members, parts of vectors and elements of matrices.
#include "world.hlsl"

struct S { float2 a; uint2 b; row_major float2x2 m; };
RWByteAddressBuffer o : register(u0);
RWStructuredBuffer<uint4> us : register(u1);
void put(uint at, S s) { us[at] = uint4(asuint(s.a), s.b); us[at + 1] = asuint((float4)s.m); }

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    S s; s.a = f[i].xy; s.b = i; s.m = (float2x2)f[15 - i]; put(i * 2, s); us[i * 2].w = 5; us[i * 2 + 32].yx = uint2(i, 7);
    us[i * 2 + 33][1] = i * 3; us[i * 2 + 33].z |= 0xf0f0f0f0; us[i * 2 + 33].x += i; o.Store(i * 4, us[(i * 2) + 32].y);
}
