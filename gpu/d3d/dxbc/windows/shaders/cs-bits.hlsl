// stage cs
// models 5_0 5_1
// Counting, finding and turning bits.
#include "world.hlsl"
RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256;
    int4 a = n[i], s = int4(i, -(int)i, 1 << i, 0x80000000 >> i);
    uint4 u = a, v = s;
    PUT(countbits(u)) PUT(countbits(v))
    PUT(firstbithigh(u)) PUT(firstbithigh(v))
    PUT(firstbithigh(a)) PUT(firstbithigh(s))
    PUT(firstbitlow(u)) PUT(firstbitlow(v))
    PUT(reversebits(u)) PUT(reversebits(v))
    PUT(firstbithigh(uint4(0, 1, 0xffffffff, 0x80000000) + (v.x & 0)))
    PUT(firstbithigh(int4(0, -1, 1, 0x80000000) + (s.x & 0)))
}
