// stage cs
// models 4_0 4_1 5_0 5_1
// A scalar has parts too.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; float a = f[i].x; int b = n[i].y; float1 c = a; PUT(a.xxxx) PUT(b.xxxx) PUT(float4(a.xx, a.r, 1)) PUT((a + 1).xxxx) PUT(2.5f.xxxx)
    PUT(c.xxxx) PUT(float4(c.x, c.r, c, 0)) PUT((a.xx * b.x).yxyx)
    a.x = 3; PUT(a.xxxx) c.x += 2; PUT(c.xxxx) a.r *= c; PUT(a) PUT(f[i].x.xxx.xyzz) PUT((i > 3).xxxx ? a.xxxx : 0) PUT(i.xxxx)
    PUT(uint4((1).xx, (2).xx))
}
