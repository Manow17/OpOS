// stage cs
// models 4_0 4_1 5_0 5_1
// Shifts use the low five bits, and the left side says whether the sign goes along.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; int4 a = n[i]; uint4 b = (uint4)n[i], c = (uint4)n[15 - i]; PUT(a << c) PUT(a >> c) PUT(b << c) PUT(b >> c) PUT(a >> 3) PUT(b >> 3)
    PUT(a << 31) PUT(a.x >> int4(0, 1, 30, 31)) PUT(1 << (b & 31)) PUT(-1 >> (b & 31)) PUT(0x80000000 >> (c & 31))
    a <<= 2; b >>= 2; PUT(a) PUT(b) a >>= c & 7; b <<= 1; PUT(a) PUT(b)
}
