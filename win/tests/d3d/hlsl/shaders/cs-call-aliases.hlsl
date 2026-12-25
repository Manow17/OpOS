// stage cs
// models 4_0 4_1 5_0 5_1
// The same variable for several parameters: each has a copy, and they come back in their order.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

void a(inout float x, inout float y) { x += 1; y += 10; }
void b(out float x, out float y) { x = 1; y = 2; }
void c(float x, inout float y, inout float z) { y += x; z += x; y += x; }
void d(inout float2 x, inout float2 y) { x.x = y.y; y.y = 5; }

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; float p = f[i].x; a(p, p); PUT(p) b(p, p); PUT(p)
    p = f[i].y; c(p, p, p); PUT(p) float2 q = f[i].zw; d(q, q); PUT(q.xyxy)
    d(q.yx, q); PUT(q.xyxy) float r[2] = { f[i].xy }; a(r[0], r[1]); a(r[1], r[1]); PUT(float4(r[0], r[1], 0, 0))
    uint k = i & 1; a(r[k], r[0]); PUT(float4(r[0], r[1], 0, 0))
}
