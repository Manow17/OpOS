// stage cs
// models 4_0 4_1 5_0 5_1
// saturate, negation and abs in chains, where an instruction could do several at once.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; float4 a = f[i], b = f[15 - i]; PUT(saturate(a + b)) PUT(saturate(-a)) PUT(1 - saturate(a)) PUT(abs(a) - abs(b)) PUT(1 - abs(a) * b)
    PUT(abs(-a + b) + 1) PUT(saturate(a * 0.5) * 2 - 1) PUT(saturate(saturate(a) - 0.5)) PUT(abs(saturate(a) - saturate(b)) + 1) PUT(-(a - b) + 1)
    PUT(saturate(dot(a.xy, b.xy))) PUT(abs(a.x).xxxx + -a) PUT(1 - saturate(1 - a)) PUT(saturate(a.x > 0 ? a : -a))
}
