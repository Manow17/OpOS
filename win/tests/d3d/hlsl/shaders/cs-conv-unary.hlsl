// stage cs
// models 4_0 4_1 5_0 5_1
// Signs, steps and nots, before and behind.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 512; int a = n[i].x & 63; float b = f[i].x; uint c = i; float4 d = f[i]; int2 e = (int2)n[i]; int r = a++; PUT(int4(r, a, 0, 0))
    r = ++a; PUT(int4(r, a, 0, 0)) r = a--; PUT(int4(r, a, 0, 0))
    r = --a; PUT(int4(r, a, 0, 0)) float s = b++; PUT(float4(s, b, ++b, 0))
    s = --b; PUT(float4(s, b, b--, 0)) PUT(b) d++; PUT(d)
    float4 t = d++; PUT(t) PUT(d) --d.yz; PUT(d) PUT(-d) PUT(+d) PUT(- -d) PUT(-+-d)
    e++; e.x--; PUT(int4(e, -e)) PUT(uint4(~c, -c, !c, !!c)) PUT(uint4(~a, !a, !b, ~~a))
    c--; c--; PUT(c)
}
