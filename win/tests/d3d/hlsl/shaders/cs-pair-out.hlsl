// stage cs
// models 4_0 4_1 5_0 5_1
// Values that come out into variables of every other type.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

void a(out float x) { x = 2.75; }
void b(out int x) { x = -3; }
void c(out uint x) { x = 7; }
void d(out bool x) { x = true; }
void e(inout float x) { x *= 1.5; }
void g_(inout int x) { x -= 9; }
void h(inout uint x) { x = x >> 1; }
void k(inout bool x) { x = !x; }

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; float p, q, r, s; a(p); b(q); c(r); d(s); PUT(float4(p, q, r, s))
    int t, u, v, w; a(t); b(u); c(v); d(w); PUT(int4(t, u, v, w))
    bool x, y, z, zz; a(x); b(y); c(z); d(zz); PUT(uint4(x, y, z, zz))
    p = f[i].x; e(p); g_(p); PUT(p) p = i + 0.5; h(p); PUT(p)
    k(p); PUT(p) t = n[i].x & 255; e(t); PUT(t) g_(t); h(t); PUT(t)
    k(t); PUT(t) x = i & 1; e(x); PUT((uint)x) g_(x); PUT((uint)x)
    k(x); PUT((uint)x) uint o1 = i; e(o1); g_(o1); PUT(o1)
}
