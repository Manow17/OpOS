// stage cs
// models 4_0 4_1 5_0 5_1
// Structs are values.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

struct P { float2 a; int b; };
struct Q { P p; float3 c; P r[2]; };

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; P x; x.a = f[i].xy; x.b = i; P y = x; y.a.x = 5; PUT(float4(x.a, x.b, 0)) PUT(float4(y.a, y.b, 0))
    Q q; q.p = x; q.c = f[i].yzw; q.r[0] = y; q.r[1] = x; Q s = q; s.p.b++; s.r[1] = s.p; PUT(float4(s.p.a, s.p.b, q.p.b))
    PUT(float4(s.r[0].a, s.r[0].b, q.r[0].b)) PUT(float4(s.r[1].a, s.r[1].b, q.r[1].b)) PUT(float4(s.c, 1))
    P t; if (i & 1) t = x; else t = y; PUT(float4(t.a, t.b, 0))
    q = s; q.r[0].a = q.c.zy; PUT(float4(q.r[0].a, q.r[1].a))
    const P z = { 1, 2, 3 }; PUT(float4(z.a, z.b, 0)) P u[3] = { x, y, z }; u[i % 3].a.y = 8; u[(i + 1) % 3] = u[i % 3]; PUT(float4(u[0].a, u[1].a))
    PUT(float4(u[2].a, u[2].b, u[1].b))
}
