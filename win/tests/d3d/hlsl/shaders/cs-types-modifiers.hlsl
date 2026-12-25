// stage cs
// models 4_0 4_1 5_0 5_1
// const, static, uniform, volatile, extern and precise where they may stand.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

static const uint a = 3, b[2] = { 1, 2 };
const static float c = 1.5;
uniform const float d;
extern uniform float4 e;
static int g_ = 4;
float h(const float x, const in float y, uniform float z) { const float t = x + y; return t * z; }
precise float k(precise float x) { precise float t = x * x; return t; }
inline float l(float x) { return x; }

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; const uint q = a + i; static const float2 r = { 1, 2 }; volatile float s = f[i].x; s += 1; PUT(uint4(q, b[i & 1], g_, 0))
    PUT(float4(c, r, s)) PUT(float4(h(1, f[i].x, 3), k(f[i].x), l(5), 0))
    row_major const float2x2 u = { 1, 2, 3, 4 }; PUT((float4)u)
}
