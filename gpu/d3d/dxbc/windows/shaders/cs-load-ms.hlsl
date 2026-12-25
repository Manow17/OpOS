// stage cs
// models 4_1 5_0 5_1
// Samples by number.
#include "world.hlsl"
RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256;
    PUT(tm.Load(int2(i & 7, i >> 1), 0))
    PUT(tm.Load(int2(i & 7, i >> 1), i & 3))
    PUT(tm.Load(int2(i & 3, 2), 3, int2(4, -1)))
    PUT(tm.Load(int2(7 + i, 2), 1))
    PUT(tma.Load(int3(i & 7, i >> 1, i & 1), 1))
    PUT(tma.Load(int3(i & 7, 5, 1), (i >> 1) & 3).wzyx)
    PUT(tma.Load(int3(i & 3, 5, 0), 2, int2(1, 1)))
#if __SHADER_TARGET_MAJOR >= 5
    PUT(tm.sample[2][uint2(i & 7, 1)])
#endif
}
