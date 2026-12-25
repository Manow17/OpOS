// stage cs
// models 4_0 4_1 5_0 5_1
// The same with vectors, and vectors cut short.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; float4 a = f[i]; int4 b = n[i]; uint4 c = (uint4)n[15 - i] & 0xffffff; bool4 d = n[i] > 9; float4 r = b; PUT(r)
    r = c; PUT(r) r = d; PUT(r) int4 s = a; PUT(s) s = c; PUT(s)
    s = d; PUT(s) uint4 t = abs(a); PUT(t) t = b; PUT(t)
    t = d; PUT(t) bool4 u = a - 1; PUT(uint4(u)) u = b; PUT(uint4(u))
    u = c; PUT(uint4(u)) float3 v = (float3)a; int2 w = (int2)a; float x = (float)a; uint3 y = (uint3)b; PUT(float4(v, x)) PUT(uint4(w, y.yz))
}
