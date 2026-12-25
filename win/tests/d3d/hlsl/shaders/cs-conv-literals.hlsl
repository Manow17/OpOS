// stage cs
// models 4_0 4_1 5_0 5_1
// Numbers as they are written.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; PUT(uint4(017, 0x1F, 0xFE, 4294967295)) PUT(uint4(1u, 2U, 3l, 4L)) PUT(uint4(0xffffffff, 2147483648, -1, 0x80000000))
    PUT(float4(1., .5, 1.5f, 2.5F)) PUT(float4(1e2, 1E-2, 2.5e+1, 3e0f)) PUT(float4(1.5h, 2.H, 3.25h, 1e1h))
    PUT(float4(1 / 2, 1 / 2.0, 1.0 / 2, 7 / 2 * 2.0)) PUT(float4(3 % 2, 3.5 % 2, -7 / 2, -7 % 3)) PUT(uint4(1 << 4, 256 >> 3, 1 << 31, -16 >> 2))
    PUT(uint4(7 & 3, 7 | 8, 7 ^ 2, ~7)) PUT(uint4(3 > 2, 2.5 < 2, 1 == 1.0, 'a')) PUT(uint4('0', '\n', '\\', '\x41'))
    PUT(uint4(i + 010, i * 0x10, i - 1, 1 - i))
}
