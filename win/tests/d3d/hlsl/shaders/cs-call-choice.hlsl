// stage cs
// models 4_0 4_1 5_0 5_1
// The function that is called depends on what is known only later.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

float3 a(float3 v) { return v.zxy; }
float3 b(float3 v) { return v * 2; }
float3 c(float3 v, uint k) { return k == 0 ? a(v) : k == 1 ? b(v) : a(b(v)); }
float3 d(float3 v, uint k) { if (k == 0) return a(v); else if (k == 1) return b(v); return c(b(v), k & 1); }
float3 e(float3 v, uint n_) { [loop] for (uint k = 0; k < n_; k++) v = d(v, k % 3); return v; }

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; PUT(c(f[i].xyz, i % 3).xyzz) PUT(d(f[i].yzw, i % 4).xyzz) PUT(e(f[i].xyz, i & 3).xyzz) PUT((i & 1 ? a(f[i].xyz) : b(f[i].xyz)).xyzz)
}
