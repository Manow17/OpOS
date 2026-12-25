// stage cs
// models 4_0 4_1 5_0 5_1
// One expression with a great many parts.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; float4 a = f[i]; int4 b = n[i] & 255;
    PUT(((((a + 1) * 2 - 3) * a.x + (a.y - (a.z * (a.w + 1)))) * 0.5 + a.wzyx - (a.xxyy * a.zzww - (a + (a - (a * (a + (a - 1))))))) * 0.25)
    PUT(b * 2 + b / 3 - b % 5 + (b << 1) - (b >> 1) + (b & 7) - (b | 8) + (b ^ 9) + ~b - -b + (b > 3 ? b : -b) + (b == 4) - !b)
    PUT(a.x > 0 && a.y > 0 || a.z > 0 && (a.w > 0 || a.x < 1) ? a.x + a.y * a.z : (a.x < -1 ? 1 : 2) + (a.w > a.z ? a.w - a.z : a.z - a.w))
}
