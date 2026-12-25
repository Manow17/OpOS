// stage cs
// models 4_0 4_1 5_0 5_1
// Expressions of constants: which type they are worked out in.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

static const float third = 1.0 / 4;
static const int big = 0x7fffffff;
static const uint all_ = ~0u;
static const float4 v = float4(1, 2, 3, 4) * 2;
static const int k[3] = { 1 + 1, 2 * 3, 7 - 9 };
static const bool yes = 3 > 2 && !false;
static const float2x2 m = { 1, 2, 3, 4 };

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; PUT(float4(third, 1 / 4, 1 / 4.0, 3 * third)) PUT(uint4(big + 1, big * 2, all_ + 2, all_ / 3)) PUT(v.wzyx)
    PUT(int4(k[0], k[1], k[2], k[k[0]])) PUT(uint4(yes, !yes, yes + yes, yes ? 5 : 6)) PUT(float4(v.x + v[1], m._m10, m[1][1], dot(v, 1)))
    PUT(uint4(all_ >> 4, -1 >> 4, (uint)-1 >> 4, 1u - 2u > 0)) PUT(float4((int)2.9, (int)-2.9, (uint)3.99, (bool)0.1))
    PUT(int4(5 / -2, -5 % 3, 5 % -3, -5 / 2)) PUT(float4(1e10 * 1e10 > 1e15, 16777217, 0.1 + 0.2 > 0.25, 1.0 - 0.75))
    PUT(int4(max(big, -big), (big >> 16) << 16, big & 255, big ^ -1))
}
