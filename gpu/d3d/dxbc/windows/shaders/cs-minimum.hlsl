// stage cs
// models 4_0 5_0 5_1
// Types of at least 16 or 10 bits, with values that fit in them.
#include "world.hlsl"
RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256;
    min16float4 a = f[i], b = f[15 - i], c = 0.5;
    min16int4 k = (int4)(n[i] % 100), m = (int4)(i & 7) - 3;
    min16uint4 u = (uint4)n[i] & 127, w = i + 1;
    min10float2 t = (i & 3) * 0.25;
    min12int2 z = (int)(i & 7) - 4;
    PUT(float4(a + b))
    PUT(float4(a * b + c))
    PUT(float4(min(a, -b)))
    PUT(int4(k + m))
    PUT(int4(k * m))
    PUT(int4(k >> 1))
    PUT(uint4(u + w))
    PUT(uint4(u << 2 | w))
    PUT(uint4(u / w))
    PUT(float4(t, t * 0.5 - 0.25))
    PUT(int4(z, z * 3))
    PUT(uint4(a < b))
    PUT(float4(k)) PUT(float4(u))
    PUT(int4(a)) PUT(float4(i & 1 ? a : b))
}
