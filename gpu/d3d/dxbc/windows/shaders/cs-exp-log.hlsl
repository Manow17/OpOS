// stage cs
// models 4_0 4_1 5_0 5_1
// inexact
// Powers of two and logarithms.
#include "world.hlsl"
RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256;
    float4 a = f[i], b = abs(f[15 - i]) + 0.25;
    PUT(exp2(a))
    PUT(exp2(float4(i, -(int)i, i * 10.0, i * -10.0)))
    PUT(log2(b))
    PUT(log2(float4(1 << i, i + 1, 1e20 * b.x, 1e-20 * b.y)))
    PUT(saturate(exp2(-abs(a))))
    PUT(saturate(log2(b)))
    PUT(float4(log2(i * 0.0), exp2(i + 1000.0), exp2(i - 1000.0), exp2(i * 0.0)))
}
