// stage cs
// models 4_0 4_1 5_0 5_1
// Shifts, of which only the low five bits of the count matter.
#include "world.hlsl"
RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256;
    int4 a = n[i];
    uint4 u = a, by = uint4(i, 31 - i, i + 24, 0 - i), odd = uint4(31, 32, 33, 0xffffffff) + (n[i] & 0);
    PUT(a << by)
    PUT(a >> by)
    PUT(u >> by)
    PUT(a << odd)
    PUT(a >> odd)
    PUT(u >> odd)
    PUT(a << 3)
    PUT(a >> 5)
    PUT(u >> 7)
    PUT(1u << by)
    PUT((u << by) | (u >> (32 - by)))
}
