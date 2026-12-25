// stage cs
// models 4_0 4_1 5_0 5_1
// Results of loads cut and put in places at once.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; uint2 p = uint2(i & 7, i >> 1); float4 a = f[i]; a.zx = t2[p].wy; PUT(a)
    a.xyz += t2.Load(int3(p, 0)).yyx; PUT(a) float b = (float)t2[p]; PUT(b)
    int3 c = ti[p & 7].bgr; PUT(c.xyzz) a = tu[p & 7] & 0xffffff; PUT(a)
    a[1] = tb[i].w; PUT(a) PUT(t2[p] * t2[p.yx] + tb[p.y])
    bool d = tu[p & 7].x > 100; PUT((uint)d) uint4 e = t2[p] * 255 + 0.5; PUT(e) PUT(t2[tu[p & 7].xy & 7])
}
