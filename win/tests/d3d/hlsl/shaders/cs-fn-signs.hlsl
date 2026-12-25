// stage cs
// models 4_0 4_1 5_0 5_1
// abs, sign, min, max, clamp, saturate, step of floats and of integers.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 512; float4 a = f[i], b = f[15 - i]; int4 c = n[i], d = n[15 - i]; uint4 e = (uint4)c; PUT(abs(a)) PUT(abs(c)) PUT(sign(a)) PUT(sign(c))
    PUT(min(a, b)) PUT(max(a, b)) PUT(min(c, d)) PUT(max(c, d)) PUT(min(e, 100)) PUT(max(e, (uint4)d)) PUT(clamp(a, -1, 1)) PUT(clamp(c, -100, 100))
    PUT(clamp(e, 5, 5000)) PUT(saturate(a)) PUT(saturate(a * 0.25 + 0.5)) PUT(step(a, b)) PUT(step(0, a)) PUT(min(a, 1).yxwz + max(a.x, b))
    PUT(abs(-a) - -abs(a)) PUT(clamp(a, b.x, b.x + 1)) PUT(sign(c) * sign(a)) PUT(max(max(a.x, a.y), max(a.z, a.w)))
}
