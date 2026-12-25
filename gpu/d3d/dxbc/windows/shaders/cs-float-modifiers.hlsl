// stage cs
// models 4_0 4_1 5_0 5_1
// Saturate, minus and absolute value in every place they can stand.
#include "world.hlsl"
RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256;
    float4 a = f[i], b = f[15 - i], c = f[(i + 5) & 15];
    PUT(saturate(a))
    PUT(saturate(a + b))
    PUT(saturate(a * b))
    PUT(saturate(a * b + c))
    PUT(-a * abs(b))
    PUT(-abs(a) + -b)
    PUT(abs(a) * -abs(b) - abs(c))
    PUT(max(-a, abs(b)))
    PUT(min(-abs(a), -b))
    PUT(saturate(-abs(a) * -b + 0.5))
    PUT(uint4(abs(a) < -b))
    PUT(saturate(dot(a, -b)) + saturate(i * 0.125 - 0.5))
    PUT(saturate(asfloat(0x7fc00000 + i) + a)) // of a NaN: 0
    PUT(saturate(floor(-a)))
    PUT(-saturate(max(a, b)))
}
