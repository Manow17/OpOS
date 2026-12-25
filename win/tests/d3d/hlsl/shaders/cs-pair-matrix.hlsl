// stage cs
// models 4_0 4_1 5_0 5_1
// Matrices of every type assigned to and mixed with each other.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; float2x2 a = (float2x2)f[i]; int2x2 b = (int2x2)(n[i] & 63); uint2x2 c = i; bool2x2 d = a > 0; PUT((float4)(a + b))
    PUT((float4)(a * d)) PUT((int4)(b + d)) PUT((uint4)(c * b))
    a = b; PUT((float4)a) b = (float2x2)f[i]; PUT((int4)b)
    d = b; PUT((uint4)d) c = d; PUT((uint4)c) a[0] = c[1]; b[1] = f[i].zw; PUT((float4)a) PUT((int4)b) PUT(mul(b, f[i].xy).xyxy) PUT((int4)mul(c, b))
    PUT((float4)(d ? a : b) + 1)
}
