// stage cs
// models 5_0 5_1
// Load, Store and their kin of all widths in a raw buffer.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; o.Store(at, i); o.Store2(at + 4, uint2(1, 2)); o.Store(at + 12, f[i].x); at += 16; o.Store3(at, asuint(f[i].xyz)); at += 16;
    uint r = tr.Load(i * 4); uint2 s = tr.Load2(i * 8); uint3 t = tr.Load3(i * 12); uint4 u = tr.Load4(i * 16); PUT(uint4(r, s, 0)) PUT(t.xyzz) PUT(u)
    PUT(asfloat(tr.Load4(i * 16)).wzyx) uint w = o.Load(i * 256); PUT(w) PUT(tr.Load2(tr.Load(0) & 60).yxyx)
    uint d; tr.GetDimensions(d); PUT(d) o.GetDimensions(d); PUT(d)
}
