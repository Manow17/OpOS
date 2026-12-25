// stage cs
// models 4_0 4_1 5_0 5_1
// Names that are also names of types, members, functions and semantics.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

struct color { float4 color; };
color make(float4 v) { color c; c.color = v; return c; }
float texture_(float t) { return t; }
struct sampler_ { float point_; };
float position(float x) { return x * 2; }

namespace space {
    static float x = 4; float get() { return x; } namespace in_ { float get() { return x + 1; } }
}
static float y = space::x;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; color c = make(f[i]); PUT(c.color) float color = 3; PUT(color)
    sampler_ s; s.point_ = 6; PUT(s.point_) float r = 1, g = 2, b_ = 3; PUT(float4(r, g, b_, c.color.r))
    float SV_Target = 4; PUT(SV_Target) PUT(position(texture_(2))) PUT(float4(space::get(), space::in_::get(), space::x, y))
    float max_ = max(r, g), min = 5; PUT(float4(max_, min, 0, 0))
    float _ = 1, __a = 2, A = 3, a = 4; PUT(float4(_, __a, A, a))
}
