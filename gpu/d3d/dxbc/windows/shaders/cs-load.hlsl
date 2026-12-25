// stage cs
// models 4_0 4_1 5_0 5_1
// Texels by whole numbers from every kind of texture, with mips and offsets.
#include "world.hlsl"
RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256;
    PUT(t2.Load(int3(i, i >> 1, 0)))
    PUT(t2.Load(int3(i & 1, i >> 3, 2)))
    PUT(t2.Load(int3(i & 3, 0, i & 3)))
    PUT(t2.Load(int3(i & 7, 3, 1), int2(1, -2)))
    PUT(t2.Load(int3(i * 2, 0, 0), int2(-8, 7)))
    PUT(t2a.Load(int4(i & 7, i >> 1, i % 3, 0)))
    PUT(t2a.Load(int4(i & 3, 1, 2, 1), int2(1, 2)))
    PUT(t2a.Load(int4(1, 1, i, 0)))
    PUT(t3.Load(int4(i & 7, i & 3, i >> 2, 0)))
    PUT(t3.Load(int4(i & 3, 1, i & 1, 1), int3(-1, 0, 1)))
    PUT(float4(t1.Load(int2(i, 0)), t1.Load(int2(i & 7, 1)), t1.Load(int2(i & 3, 2), 1), t1.Load(int2(i, i & 7))))
    PUT(float4(t1a.Load(int3(i, i % 3, 0)), t1a.Load(int3(i & 7, 2, 1)), t1a.Load(int3(i & 3, 1, 2), -1), t1a.Load(int3(i, i, 0))))
    PUT(float4(td.Load(int3(i, 15 - i, 0)), td.Load(int3(i & 7, 1, 1)), td[uint2(3, i)], td.Load(int3(16, i, 0))))
#if __SHADER_TARGET_MAJOR >= 5
    PUT(t2.mips[1][uint2(i & 7, 2)])
    PUT(t2a.mips[2][uint3(i & 1, 1, 1)])
#endif
}
