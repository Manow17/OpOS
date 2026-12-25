// stage cs
// models 4_0 4_1 5_0 5_1
// A cast of a number to a struct sets everything.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

struct A { float a; int2 b; bool c; float2x2 d; };
struct B { A x[2]; uint y; };

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; A a = (A)0; PUT(float4(a.a, a.b, a.c)) PUT((float4)a.d)
    a = (A)2.75; PUT(float4(a.a, a.b, a.c)) PUT((float4)a.d)
    B b = (B)i; PUT(float4(b.x[1].a, b.x[0].b, b.x[1].c)) PUT((float4)b.x[1].d) PUT(b.y)
    float c[3] = (float[3])f[i].y; PUT(float4(c[0], c[1], c[2], 0))
    float3 v = (float3)(float[3])c; PUT(v.xyzz) b = (B)0; b.x[0] = a; PUT(float4(b.x[0].a, b.x[1].a, b.x[0].b))
    struct { float x; int y; } e = { 1.5, 2.5 }; PUT(float4(e.x, e.y, 0, 0))
}
