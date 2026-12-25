// stage cs
// models 4_0 4_1 5_0 5_1
// inexact
// Sines and their kin, and back.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; float4 a = f[i] * 0.25, b = clamp(f[i] * 0.125, -0.9, 0.9); PUT(sin(a)) PUT(cos(a)) PUT(tan(b))
    float4 s, c; sincos(a, s, c); PUT(s) PUT(c) PUT(asin(b)) PUT(acos(b)) PUT(atan(a)) PUT(atan2(a, abs(b) + 1)) PUT(atan2(a, -1 - abs(b)))
    PUT(sinh(b)) PUT(cosh(b)) PUT(tanh(b)) PUT(radians(float4(180, 90, i, 45))) PUT(degrees(b))
    float x, y; sincos(a.x + a.y, x, y); PUT(float4(x, y, 0, 0))
}
