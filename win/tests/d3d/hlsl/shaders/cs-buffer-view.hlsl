// stage cs
// models 4_0 4_1 5_0 5_1
// Memory that is one thing in one buffer and another in the next, both at the same place.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

cbuffer A : register(b1) { uint4 a[4]; }
cbuffer B : register(b0) { int4 b[4]; }
cbuffer C : register(b2) { row_major float4x4 c; }

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; PUT(a[i & 3]) PUT(asfloat(b[i & 3])) PUT(b[1] >> 23 & 255) PUT(c[i & 3]) PUT(mul(c, asfloat(b[0]))) PUT(mul(asfloat(b[0]), c))
}
