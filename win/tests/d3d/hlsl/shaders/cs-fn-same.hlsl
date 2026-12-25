// stage cs
// models 4_0 4_1 5_0 5_1
// The same thing worked out twice, and things that look the same but are not.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; float4 a = f[i]; float4 b = a * 2 + 1; float4 c = a * 2 + 1; a.x += 1; float4 d = a * 2 + 1; PUT(b) PUT(c) PUT(d) PUT(b + c + d)
    int4 e = n[i] >> 2, g_ = (uint4)n[i] >> 2; PUT(e) PUT(g_) PUT(e - g_)
    float t = a.x * a.y; a.y = 3; float u = a.x * a.y; PUT(float4(t, u, t - u, t + u)) PUT(asuint(a.x) == asuint(a.y) ? 1 : 2)
    bool p = a.x < a.z, q = a.z > a.x, r = !(a.x >= a.z); PUT(uint4(p, q, r, p == q))
}
