// stage cs
// models 4_0 4_1 5_0 5_1
// Lists that hold calls and expressions, and lists for statics.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

float2 two(float x) { return float2(x, -x); }
struct S { float2 a; int b[2]; float c; };
static float4 all_ = { 1, 2, 3, 4 };
static S s0 = { 1, 2, 3, 4, 5 };
static int count_ = 1 + 2 * 3;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; S s = { two(f[i].x), i, i + 1, two(3) .y }; PUT(float4(s.a, s.c, 0)) PUT(int4(s.b[0], s.b[1], s0.b[1], s0.c))
    float4 t[2] = { two(1), two(2), f[i] + 1 }; PUT(t[0]) PUT(t[1]) PUT(all_ + s0.a.x)
    S u[2] = { s, s0 }; PUT(float4(u[1].a, u[0].c, u[1].b[0]))
    float3x2 m = { two(1), two(i), two(5) }; PUT(float4(m[1], m[2])) PUT(count_)
}
