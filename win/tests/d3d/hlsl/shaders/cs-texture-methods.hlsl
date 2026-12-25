// stage cs
// models 4_0 4_1 5_0 5_1
// Loads with every kind of coordinate, and with offsets.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; uint2 p = uint2(i & 7, i >> 1); PUT(t2.Load(int3(p, 0))) PUT(t2.Load(int3(p, 1), int2(1, -1))) PUT(t2[p]) PUT(t2.mips[1][p >> 1])
    PUT(t2a.Load(int4(p & 7, 1, 0))) PUT(t2a[uint3(p & 7, 2)]) PUT(t3.Load(int4(p & 3, 1, 0))) PUT(tu[p & 7]) PUT(ti.Load(int3(p & 7, 0)).wzyx)
    PUT(t1.Load(int2(i, 0))) PUT(t1a.Load(int3(i, 1, 1))) PUT(tb[i].yx.xyxy) PUT(tbu[i]) PUT(td.Load(int3(p, 0)).xxxx)
    PUT(t2a.mips[1][uint3(p & 3, 1)])
}
