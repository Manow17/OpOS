// stage cs
// models 4_0 4_1 5_0 5_1
// inexact
// Exponents and logarithms.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; float4 a = f[i], b = abs(f[i]) + 0.5; PUT(exp(a * 0.25)) PUT(exp2(a)) PUT(log(b)) PUT(log2(b)) PUT(log10(b)) PUT(pow(b, 2))
    PUT(pow(b, 0.5)) PUT(pow(b, a * 0.25)) PUT(pow(2, a)) PUT(pow(b, 3)) PUT(exp2(float4(0, 1, -1, 10))) PUT(pow(b.x, b * 0.5)) PUT(ldexp(b, 3))
    PUT(ldexp(a, a.wzyx * 0 + 2)) PUT(pow(b, 1)) PUT(pow(b, -1))
}
