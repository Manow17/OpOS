// stage cs
// models 4_0 4_1 5_0 5_1
// Assigning parts across types.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; float4 a = f[i]; int4 b = n[i] & 1023; uint4 c = i; bool4 d = false; a.xw = b.yz; PUT(a)
    b.yx = a.xz; PUT(b) c.zyx = b.xyz; PUT(c) d.yz = b.xw; PUT(uint4(d))
    d.xw = a.xy; PUT(uint4(d)) a.yz = d.xw; PUT(a) a.x = d.y + d.z; PUT(a)
    b.w = 2.75; PUT(b) b.xy = float2(3.5, -3.5); PUT(b)
    c.w = true; PUT(c) a.xyz = b.x; PUT(a) a.xy = f[i ^ 1].zwx.xy; PUT(a)
}
