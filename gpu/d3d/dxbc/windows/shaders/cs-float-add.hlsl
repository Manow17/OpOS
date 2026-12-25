// stage cs
// models 4_0 4_1 5_0 5_1
// Sums, products, and both at once, of numbers small enough to stay exact.
#include "world.hlsl"
RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256;
    float4 a = f[i], b = f[15 - i], c = f[(i + 5) & 15];
    PUT(a + b)
    PUT(a - b.wzyx)
    PUT(a * b)
    PUT(a * b + c)
    PUT(c.x - a * b)
    PUT(a * 0.5 + 3)
    PUT(float4(a.x + b.y, a.yz * c.xw, a.w * b.w - c.z))
    PUT(a * 2 - b * 4 + c * 8)
    PUT((a + b) * (a - b))
    PUT(lerp(a, b, 0.25))
    PUT(a.xxyy * b.xyxy + a.zzww)
}
