// stage cs
// models 4_0 5_0 5_1
// Patterns the compiler makes bit field instructions of.
#include "world.hlsl"
RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256;
    int4 a = n[i];
    uint4 u = a, v = n[15 - i];
    PUT((u >> 4) & 0xff)
    PUT((u >> uint4(1, 8, 16, 24)) & uint4(1, 0xf, 0xff, 0x7f))
    PUT((a << 8) >> 16)
    PUT((a << int4(31, 24, 16, 1)) >> int4(31, 24, 20, 1))
    PUT((u & 0xffff00ff) | ((v & 0xff) << 8))
    PUT((u & 0xffff) | (v << 16))
    PUT((v & 0x3ff) << 5)
    PUT((u & ~0xf0) | ((i & 0xf) << 4))
    PUT(uint4(u.x & 31, (u.x >> 5) & 63, u.x >> 11 & 31, u.x >> 16))
    PUT((u.x & 31) | ((u.y & 63) << 5) | ((u.z & 31) << 11) | (u.w << 16))
    PUT(((u >> 8) & 0x00ff00ff) | ((u << 8) & 0xff00ff00))
}
