// stage cs
// models 4_0 4_1 5_0
// x++ gives the old value, ++x the new one, and each acts at once where fxc says so.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; uint a = i; uint b = a++; PUT(uint4(a, b, 0, 0))
    b = a++ * 2; PUT(uint4(a, b, 0, 0)) b = ++a + 1; PUT(uint4(a, b, 0, 0))
    uint c[4] = { 5, 6, 7, 8 }; a = 0; c[a++] = 50; c[a++] = 60; PUT(uint4(c[0], c[1], a, 0))
    c[a]--; PUT(uint4(c[2], a, 0, 0)) c[--a] += 5; PUT(uint4(c[1], a, 0, 0))
    float4 v = f[i]; float4 w = v++ * 2; PUT(v) PUT(w) w = --v; PUT(w)
    v.x++; v.zy--; PUT(v) int2 k = n[i].xy; int2 m = k--; PUT(int4(k, m))
    m = -k++; PUT(int4(k, m))
}
