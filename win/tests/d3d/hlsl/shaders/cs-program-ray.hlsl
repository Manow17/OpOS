// stage cs
// models 4_0 4_1 5_0 5_1
// A ray against boxes and spheres in a table, with an early way out.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

struct Ray { float3 o; float3 d; };
struct Hit { float t; int id; };
static const float4 boxes[3] = { { 0, 0, 4, 1 }, { 2, 0, 8, 2 }, { -2, 1, 2, 0.5 } };

bool slab(Ray r, float4 b, inout Hit h, int id) {
    float3 lo = b.xyz - b.w, hi = b.xyz + b.w; if (any(r.o.xy < lo.xy) || any(r.o.xy > hi.xy)) return false; float t = lo.z - r.o.z;
    if (t < 0 || t > h.t) return false; h.t = t; h.id = id; return true;
}

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; Ray r; r.o = float3(f[i].xy, -1); r.d = float3(0, 0, 1); Hit h; h.t = 1000; h.id = -1; uint count = 0;
    for (int k = 0; k < 3; k++) if (slab(r, boxes[k], h, k)) count++; PUT(float4(h.t, h.id, count, 0))
    float3 hit = r.o + r.d * (h.id >= 0 ? h.t : 0); PUT(hit.xyzz)
    Hit all_[3]; for (int j = 0; j < 3; j++) { all_[j] = h; slab(r, boxes[j], all_[j], j); }
    PUT(float4(all_[0].t, all_[1].t, all_[2].t, all_[i % 3].id))
}
