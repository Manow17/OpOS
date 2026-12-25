// stage cs
// models 4_0 4_1 5_0 5_1
// Structs without a name and structs inside structs.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

struct B { int z; };
struct A { struct { int x; float y; } in_; B b[2]; float w; };
typedef struct { float2 q; } T;
static struct { float a; int b; } state = { 1.5, 2 };
typedef A Same;
typedef float3 Three;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; A a; a.in_.x = i; a.in_.y = f[i].x; a.b[0].z = 5; a.b[1].z = n[i].x; a.w = 2; PUT(float4(a.in_.x, a.in_.y, a.b[0].z, a.w))
    PUT(a.b[i & 1].z) T t; t.q = f[i].zw; PUT(t.q.xyxy)
    state.b += i; PUT(float4(state.a, state.b, 0, 0)) Same s = a; s.b[1].z++; PUT(int4(s.b[0].z, s.b[1].z, a.b[1].z, 0))
    Three h = 5; PUT(h.xyzz) struct Here { float2 a; int b; } u = { 1, 2, 3 }; Here v = u; v.b += i; PUT(float4(v.a, v.b, u.b))
}
