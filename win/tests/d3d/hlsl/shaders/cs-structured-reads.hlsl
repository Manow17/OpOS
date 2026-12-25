// stage cs
// models 5_0 5_1
// Members of elements with constant and variable indices.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; PUT(ts[i].a) PUT(ts[i].b.zyxx) PUT(ts[3].c)
    Thing t = ts[i ^ 1]; PUT(float4(t.a.xy, t.c, 0)) PUT(t.b.xyzz) PUT(ts.Load(i + 2).a.wzyx) PUT(uint4(ts[i].b[i % 3], ts[ts[i].b.x & 15].b.y, 0, 0))
    uint c, s; ts.GetDimensions(c, s); PUT(uint4(c, s, 0, 0))
    float4 u = 0; [loop] for (uint k = 0; k < i; k++) u += ts[k].a * ts[k].c; PUT(u) PUT(i & 1 ? ts[i].a : ts[0].a)
}
