// stage cs
// models 4_0 4_1 5_0 5_1
// ?: in ?:, for vectors by component, and as a place for values of calls.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

float g_(float x, float y) { return x * 10 + y; }

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; float4 a = f[i], b = f[15 - i]; PUT(a > b ? a : b) PUT(a.x > 0 ? a.y > 0 ? 1 : 2 : a.y > 0 ? 3 : 4) PUT(a > 0 ? a > 1 ? 2 : 1 : b)
    PUT(i < 2 ? a : i < 4 ? b : i < 6 ? a + b : a - b) PUT(g_(i & 1 ? a.x : b.x, a.y > b.y ? 1 : 0)) PUT((i & 1 ? a : b).wzyx)
    PUT((a.xy > b.xy ? a.zw : b.zw).xyxy) PUT(-(i & 2 ? a : -b)) PUT(bool4(i & 1, i & 2, i & 4, 1) ? n[i] : n[15 - i]) PUT((a == b) ? 1 : 0)
    bool4 c = a.x > 0 ? a > b : a < b; PUT(uint4(c)) PUT((i > 3 ? 1 : 0) + (i > 5 ? 10 : 20)) PUT(a.x > 0 ? 1 : 0.5)
    int k = i > 3 ? -1 : 1u; PUT(k)
}
