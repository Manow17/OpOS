// stage cs
// models 4_0 4_1 5_0 5_1
// Vectors, arrays and structs of as many parts turn into each other.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

struct A { float2 a; float2 b; };
struct B { float a; float3 b; };
struct C { int a[4]; };
struct D { A a; };

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; A a = (A)f[i]; PUT(float4(a.a, a.b)) B b = (B)a; PUT(float4(b.a, b.b))
    float4 v = (float4)b; PUT(v) C c = (C)n[i]; PUT(int4(c.a[0], c.a[1], c.a[2], c.a[3]))
    float w[4] = (float[4])f[i]; PUT(float4(w[3], w[2], w[1], w[0]))
    v = (float4)w; PUT(v.yxwz) D d = (D)a; PUT(float4(d.a.b, d.a.a))
    a = (A)d; PUT(float4(a.a, a.b)) float2x2 m = (float2x2)a; PUT((float4)m)
    c = (C)f[i]; PUT(int4(c.a[0], c.a[1], c.a[2], c.a[3]))
    float2 s = (float2)a; PUT(s.xyxy)
}
