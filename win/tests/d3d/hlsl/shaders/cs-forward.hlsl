// stage cs
// models 4_0 4_1 5_0 5_1
// Functions declared before they are written, more than once, with calls in between.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

float a(float x);
float b(float x);
float c(float x) { return a(x) + b(x); }
float b(float x) { return a(x) * 2; }
float a(float y) { return y - 1; }
void set(out float x, inout float y);
void set(out float p, inout float q) { p = q; q = 0; }

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; PUT(float4(a(f[i].x), b(f[i].x), c(f[i].x), 0))
    float x, y = f[i].y; set(x, y); PUT(float4(x, y, 0, 0))
}
