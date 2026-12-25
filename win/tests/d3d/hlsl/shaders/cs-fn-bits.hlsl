// stage cs
// models 5_0 5_1
// Counting and finding bits.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; int4 a = n[i]; uint4 b = (uint4)a; PUT(countbits(b)) PUT(reversebits(b)) PUT(firstbithigh(b)) PUT(firstbithigh(a))
    PUT(firstbitlow(b)) PUT(countbits(b.xy).xyxy) PUT(reversebits(i)) PUT(firstbithigh(i)) PUT(firstbitlow(i * 8)) PUT(countbits(0xff00ffu))
    PUT(uint4(firstbithigh(0u), firstbitlow(0u), firstbithigh(-1), firstbithigh(1u << i))) PUT(msad4(b.x, b.yz, b)) PUT((b >> 4) & 0xff)
    PUT((b & ~0xff0u) | ((i << 4) & 0xff0)) PUT((a << 12) >> 20)
}
