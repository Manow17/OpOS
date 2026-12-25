// stage cs
// models 4_0 4_1 5_0 5_1
// Long chains and expressions with many parts in the air at once.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

float4 mix(float4 a, float4 b, float4 c) { return a * 0.5 + b * 0.25 - c; }
float4 deep(float4 x) { return mix(mix(x, x.yzwx, x.zwxy), mix(x.wxyz, x, 1), mix(2, x.xxyy, x.zzww)); }

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; float4 a = f[i], b = f[i ^ 1], c = f[i ^ 2], d = f[i ^ 3]; PUT(((a + b) * (c - d) + (a - b) * (c + d)) * ((a + c) - (b + d) * 2))
    PUT(deep(a)) PUT(deep(b) + deep(c) * 2 - d) PUT(mix(a + (b - (c + (d - (a + (b - c))))), (((a * 2) - b) * 2 - c) * 2 - d, a.x + b.y + c.z + d.w))
    PUT((((n[i] & 15) * 3 + 1) * 5 - (((n[i] >> 4) & 15) ^ 3)) << 1)
}
