// stage cs
// models 5_0 5_1
// Groupshared structs with arrays in them, whole and by member, through functions.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

struct S { float3 a; uint b[2]; int2 c; };
groupshared S s[8];
groupshared struct { uint x; float y; } one;
S make(uint k) { S r; r.a = f[k].xyz; r.b[0] = k; r.b[1] = k * k; r.c = n[k].xy; return r; }
void swap(uint k) { S t = s[k]; s[k] = s[k + 1]; s[k + 1] = t; }

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID, uint gi : SV_GroupIndex, uint3 gid : SV_GroupID) {
    at = i * 256; s[gi] = make(i); if (gi == 3) { one.x = i; one.y = f[i].w; } GroupMemoryBarrierWithGroupSync();
    PUT(uint4(s[gi ^ 1].b[gi & 1], one.x, asuint(one.y), 0)) PUT(s[gi ^ 2].a.xyzz)
    GroupMemoryBarrierWithGroupSync(); if (!(gi & 1)) swap(gi); GroupMemoryBarrierWithGroupSync(); PUT(uint4(s[gi].b[0], s[gi].b[1], s[gi].c))
    PUT(s[gi].a.zyxx) InterlockedAdd(s[gi & 3].b[1], 10); GroupMemoryBarrierWithGroupSync(); PUT(s[gi].b[1])
}
