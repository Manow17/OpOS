// stage cs
// models 4_0 4_1 5_0 5_1
// Parameters in, out and both, with values that change type on the way in and out.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

void a(in float x, out float y, inout float z) { y = x + 1; z = z * 2 + y; x = 0; }
void b(inout int x) { x = x * 3 + 1; }
void c(out uint x, out bool y) { x = 7; y = true; }
void d(inout float4 x) { x = x.wzyx; }

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; float p = f[i].x, q, r = 5; a(p, q, r); PUT(float4(p, q, r, 0))
    a(1, p, q); PUT(float4(p, q, r, 0)) a(p + q, r, r); PUT(float4(p, q, r, 0))
    float t = 2.75; b(t); PUT(t) uint u = i; b(u); PUT(u)
    float v, w; c(v, w); PUT(float4(v, w, 0, 0)) int x; bool y; c(x, y); PUT(int4(x, y, 0, 0))
    float4 z = f[i]; d(z); PUT(z) int4 k = n[i] & 255; d(k); PUT(k)
    int m = i; a(m, m, r); PUT(float4(m, r, 0, 0))
}
