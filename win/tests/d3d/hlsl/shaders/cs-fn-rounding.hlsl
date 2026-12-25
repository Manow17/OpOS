// stage cs
// models 4_0 4_1 5_0 5_1
// floor, ceil, round, trunc, frac and what is made of them, at halves too.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; float4 a = f[i]; PUT(floor(a)) PUT(ceil(a) + 1) PUT(round(a) + 1) PUT(trunc(a) + 1) PUT(frac(a)) PUT(floor(a + 0.5))
    PUT(round(-a) + 1) PUT(ceil(a.wzyx * 2) + 1) PUT(round(float4(0.5, 1.5, 2.5, 3.5))) PUT(round(float4(-0.5, -1.5, -2.5, -3.5)) + 1)
    float4 w; PUT(modf(a, w) + 1) PUT(w + 1) int4 k; float4 z = modf(a * 1.5, k); PUT(z + 1) PUT(k) PUT(frac(-a.x)) PUT(a - floor(a) - frac(a))
}
