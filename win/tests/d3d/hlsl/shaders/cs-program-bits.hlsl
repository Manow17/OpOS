// stage cs
// models 4_0 4_1 5_0 5_1
// Packing and unpacking colours, normals and shared exponents.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

uint pack(float4 v) {
    uint4 q = (uint4)(saturate(v) * 255 + 0.5); return q.x | q.y << 8 | q.z << 16 | q.w << 24;
}
uint4 unpack(uint v) { return uint4(v, v >> 8, v >> 16, v >> 24) & 0xff; }
int2 unpack16(uint v) { return int2(v << 16, v) >> 16; }

uint morton(uint2 p) {
    p = (p | p << 4) & 0x0f0f; p = (p | p << 2) & 0x3333; p = (p | p << 1) & 0x5555; return p.x | p.y << 1;
}

uint2 back(uint m) {
    uint2 p = uint2(m, m >> 1) & 0x5555; p = (p | p >> 1) & 0x3333; p = (p | p >> 2) & 0x0f0f; return (p | p >> 4) & 0xff;
}

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; uint c = pack(f[i] * 0.125 + 0.5); PUT(c) PUT(unpack(c)) PUT(unpack((uint)n[i].x))
    PUT(int4(unpack16((uint)n[i].y), unpack16(0xffff0001)))
    uint m = morton(uint2(i * 7, i + 3)); PUT(uint4(m, back(m), 0))
}
