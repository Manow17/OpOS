// stage cs
// models 4_0 4_1 5_0 5_1
// inexact
// smoothstep, fmod and lerp with values that do not come out even.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; float4 a = f[i], b = f[15 - i]; PUT(smoothstep(-2, 2, a)) PUT(smoothstep(a, a + 1.5, b))
    PUT(smoothstep(0, float4(1, 2, 3, 4), abs(b))) PUT(fmod(a, 3)) PUT(fmod(a * 1.5, 0.75)) PUT(lerp(a, b, 0.1)) PUT(a / 3) PUT(a / (abs(b) + 1))
    PUT(1 / (abs(a) + 3)) PUT(a / 10 * 10)
}
