// stage cs
// models 4_0 4_1 5_0 5_1
// inexact
// Division, one a word.
#include "world.hlsl"
RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256;
    float4 a = f[i], b = abs(f[15 - i]) + 0.75;
    PUT(a / b)
    PUT(1 / b)
    PUT(a.xyzw / b.yyyy)
    PUT(a / -b)
    PUT(saturate(a / b))
    PUT(float4(1 / (i * 0.0), -1 / (i * 0.0), i / 3.0, 7.0 / (i + 1)))
#if __SHADER_TARGET_MAJOR >= 5
    PUT(rcp(b))
    PUT(-rcp(-b.wzyx))
    PUT(saturate(rcp(b)))
#endif
}
