// stage cs
// models 5_0 5_1
// Results the compiler may not rearrange.
#include "world.hlsl"
RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256;
    precise float4 a = f[i] * 3 + f[15 - i], b = (a + 1e8) - 1e8;
    precise float c = a.x * f[i].y; c = c + a.z;
    precise float2 e = min(a.xy, b.zw) + 0;
    float4 r = (f[i] + 1.5) - 1.5 + a;
    PUT(a) PUT(b) PUT(float4(c, e, 0)) PUT(r)
    precise uint4 u = n[i] * 3 + 1;
    PUT(u)
    PUT(mad(f[i], 2, f[15 - i]))
}
