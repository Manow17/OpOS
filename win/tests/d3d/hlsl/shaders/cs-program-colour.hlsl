// stage cs
// models 4_0 4_1 5_0 5_1
// Colour spaces, with matrices of constants, choices by component and cases.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

static const float3x3 yuv = { 0.25, 0.5, 0.25, -0.125, -0.375, 0.5, 0.5, -0.375, -0.125 };

float3 hue(uint h) {
    float k = h % 6; float3 c = float3(abs(k - 3) - 1, 2 - abs(k - 2), 2 - abs(k - 4)); return saturate(c);
}

float3 blend(float3 a, float3 b, uint mode) {
    switch (mode) {
        case 0: return a * b; case 1: return 1 - (1 - a) * (1 - b); case 2: return a < 0.5 ? 2 * a * b : 1 - 2 * (1 - a) * (1 - b);
        case 3: return abs(a - b); default: return lerp(a, b, 0.5);
    }
}

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; float3 a = saturate(f[i].xyz * 0.25 + 0.5), b = saturate(f[15 - i].xyz * 0.25 + 0.5); PUT(mul(yuv, a).xyzz + 1) PUT(hue(i).xyzz)
    PUT(blend(a, b, i % 5).xyzz + 1) PUT(blend(a, b, 2).xyzz + 1) PUT(dot(a, float3(0.25, 0.5, 0.25))) PUT((a > b ? a : b).xyzz)
}
