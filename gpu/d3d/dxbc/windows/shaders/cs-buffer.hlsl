// stage cs
// models 4_0 4_1 5_0 5_1
// Typed buffers and textures of integers, inside and out of bounds.
#include "world.hlsl"
RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256;
    PUT(tb[i])
    PUT(tb.Load(63 - i).wzyx)
    PUT(tb[i + 56])
    PUT(tb[0xffffffff - i])
    PUT(tbu[i])
    PUT(tbu[(n[i].y & 31)].yxwz)
    PUT(tbu[i * 4])
    PUT(tu[uint2(i & 7, i >> 1)])
    PUT(tu.Load(int3(7 - (i & 7), 3, 0)).wxyz)
    PUT(ti[uint2(i & 7, i >> 2)])
    PUT(-ti.Load(int3(i >> 1, 7, 0)))
    PUT(tu.Load(int3(i, i, 0)))
    PUT(ti.Load(int3(-1 - (int)i, 0, 0)))
    PUT(tu.Load(int3(0, 0, i)))
}
