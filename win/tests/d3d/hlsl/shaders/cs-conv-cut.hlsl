// stage cs
// models 4_0 4_1 5_0 5_1
// Longer vectors cut to fit shorter ones, with functions and operators.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

float2 two(float2 x) { return x * 2; }
float one(float x) { return x + 1; }

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; float4 a = f[i], b = f[15 - i]; PUT(float4(two((float2)a), one((float)b), 0))
    float2 c = (float2)a + (float2)b; PUT(c.xyxy) float3 d = a.xyz + b.yzw; PUT(d.xyzx)
    float2 e = a.zw * b.x; e += (float2)a; PUT(e.yxxy) float g = (float)a.wz; PUT(g)
    int3 k = (int3)n[i]; k.xy += (int2)n[i]; PUT(k.zyxx)
}
