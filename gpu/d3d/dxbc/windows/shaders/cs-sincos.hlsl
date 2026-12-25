// stage cs
// models 4_0 4_1 5_0 5_1
// inexact
// Sines and cosines, alone and together.
#include "world.hlsl"
RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256;
    float4 a = f[i], b = i * float4(0.1, 0.39269908, -0.78539816, 1.5), s, c;
    PUT(sin(a))
    PUT(cos(a))
    sincos(b, s, c);
    PUT(s)
    PUT(c)
    sincos(a.wz, s.xy, c.zw);
    PUT(float4(s.xy, c.zw))
    PUT(float4(sin(b.x), cos(b.y), -sin(-b.z), saturate(cos(b.w))))
}
