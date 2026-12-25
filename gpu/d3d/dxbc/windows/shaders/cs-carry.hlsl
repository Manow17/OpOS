// stage cs
// models 5_0 5_1
// Numbers of 64 bits from halves of 32.
#include "world.hlsl"
RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

uint2 add(uint2 a, uint2 b) { uint low = a.x + b.x; return uint2(low, a.y + b.y + (low < a.x)); }
uint2 sub(uint2 a, uint2 b) { return uint2(a.x - b.x, a.y - b.y - (a.x < b.x)); }
uint2 mul64(uint a, uint b) {
    uint2 p = uint2(a & 0xffff, a >> 16), q = uint2(b & 0xffff, b >> 16);
    uint low = p.x * q.x, m = p.y * q.x + (low >> 16), k = p.x * q.y + (m & 0xffff);
    return uint2((low & 0xffff) | (k << 16), p.y * q.y + (m >> 16) + (k >> 16));
}
[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256;
    uint4 a = n[i], b = n[15 - i];
    PUT(uint4(add(a.xy, b.xy), add(a.zw, b.zw)))
    PUT(uint4(sub(a.xy, b.xy), sub(a.zw, b.zw)))
    PUT(uint4(mul64(a.x, b.x), mul64(a.y, b.w)))
    PUT(uint4(add(mul64(a.x, 1000000007), uint2(b.z, 0)), sub(0, a.xy)))
}
