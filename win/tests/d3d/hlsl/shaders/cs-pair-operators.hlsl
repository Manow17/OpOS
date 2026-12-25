// stage cs
// models 4_0 4_1 5_0 5_1
// Arithmetic between every two of float, int, uint and bool, as vectors.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; float2 a = f[i].xy; int2 b = n[i].xy & 63; uint2 c = i + uint2(1, 2); bool2 d = n[i].zw > 0; PUT(float4(a + b, a - c))
    PUT(float4(a * d, a + d)) PUT(float4(b - a, c * a)) PUT(int4(b + d, b * d)) PUT(uint4(c + d, c * b)) PUT(uint4(b - c, d - c))
    PUT(int4(d + d, d * d)) PUT(int4(d - d.yx, -d)) PUT(uint4(b / c, b % c)) PUT(uint4(b & c, b | c)) PUT(uint4(b << d, c >> d))
    PUT(int4(b & d, b ^ d)) PUT(float4(a / 2, a / 4u)) PUT(float4(a / 0.5, b / 2.0)) PUT(uint4(d & d.yx, d | d.yx)) PUT(uint4(d ^ d.yx, d << 3))
}
