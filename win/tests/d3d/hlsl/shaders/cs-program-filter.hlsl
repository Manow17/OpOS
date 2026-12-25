// stage cs
// models 4_0 4_1 5_0 5_1
// Weights of a filter over neighbours in a buffer, with borders.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

static const float w[5] = { 0.0625, 0.25, 0.375, 0.25, 0.0625 };
float4 at_(int k) { return f[clamp(k, 0, 15)]; }
float4 blur(int k) { float4 r = 0; for (int j = -2; j <= 2; j++) r += at_(k + j) * w[j + 2]; return r; }
float4 median(float4 a, float4 b, float4 c) { return max(min(a, b), min(max(a, b), c)); }

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; PUT(blur(i)) PUT(median(at_((int)i - 1), at_(i), at_(i + 1)))
    float4 lo = at_(0), hi = lo; int where_ = 0;
    [loop] for (int k = 1; k < 16; k++) { float4 v = at_(k); if (v.x > hi.x) where_ = k; lo = min(lo, v); hi = max(hi, v); } PUT(lo) PUT(hi)
    PUT(where_) PUT(blur(i) - blur(15 - (int)i))
}
