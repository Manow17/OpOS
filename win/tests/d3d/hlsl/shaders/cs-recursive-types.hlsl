// stage cs
// models 4_0 4_1 5_0 5_1
// Structs in structs in structs with arrays, read by long paths.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

struct A { float2 v[2]; };
struct B { A a[2]; float k; };
struct C { B b[2]; A last; };
float2 dig(C c, uint x, uint y, uint z) { return c.b[x].a[y].v[z]; }

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; C c = (C)0; uint j, k, l;
    for (j = 0; j < 2; j++) for (k = 0; k < 2; k++) for (l = 0; l < 2; l++) c.b[j].a[k].v[l] = f[j * 4 + k * 2 + l].xy + i; c.b[1].k = 3;
    c.last = c.b[0].a[1]; PUT(float4(c.b[1].a[0].v[1], c.b[0].a[1].v[0])) PUT(float4(dig(c, 0, 1, 1), dig(c, 1, 1, 0)))
    PUT(float4(c.last.v[0], c.b[1].k, c.b[0].k)) B b = c.b[1]; b.a[0].v[0].y = -1; PUT(float4(b.a[0].v[0], c.b[1].a[0].v[0]))
    c.b[0].a[0] = b.a[0]; PUT(float4(c.b[0].a[0].v[0], c.b[0].a[0].v[i & 1]))
}
