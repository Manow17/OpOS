// stage cs
// models 4_0 4_1 5_0 5_1
// Functions that call functions, with their own variables of the same names.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

float a(float x) { float t = x + 1; return t; }
float b(float x) { float t = a(x) * 2; float s = a(t); return t + s; }
float c(float x, float t) { return b(x + t) - b(x) + a(t); }
float d(float x) { x = c(x, x); x = c(x, 1); return x; }
float e(float x);
float g_(float x) { return e(x) + 1; }
float e(float x) { return x * 3; }

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; PUT(float4(a(f[i].x), b(f[i].x), c(f[i].x, f[i].y), d(f[i].x))) PUT(float4(a(b(f[i].z)), b(a(f[i].z)), g_(f[i].w), a(a(a(1)))))
    float t = f[i].x; t = a(t) + b(t); PUT(t) PUT(c(a(t), b(i))) PUT(g_(g_(e(i))))
}
