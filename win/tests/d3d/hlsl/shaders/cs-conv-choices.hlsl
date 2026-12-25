// stage cs
// models 4_0 4_1 5_0 5_1
// The kinds of both sides of ?: meet.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; bool a = i & 1; int4 b = n[i]; float4 c = f[i]; uint4 d = i; PUT(a ? c : 1) PUT(a ? 0 : c) PUT(a ? (float4)(b & 63) : c)
    PUT(a ? b : -1) PUT(a ? d : 5) PUT(float4(a ? 1 : 0.5, a ? i : 0.25, a ? 2 : 3, a))
    bool4 e = b > 5; PUT(e ? c : -c) PUT(e ? 1 : 2) PUT(e ? c.x : c) PUT(e ? b : 0) PUT(uint4(e ? a : !a)) PUT(a ? c.xxyy : c.x)
    PUT(e.x ? e.y ? 1 : 2 : e.z ? 3 : 4) PUT(float4(e.xy ? c.xy : c.zw, 0, 0))
}
