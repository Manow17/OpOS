// stage cs
// models 4_0 4_1 5_0 5_1
// Arrays go to functions by value, and come out whole.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

float sum(float a[4]) { float r = 0.5; for (uint k = 0; k < 4; k++) { r += a[k]; a[k] = 0; } return r; }
void fill(out float a[4], float by) { for (uint k = 0; k < 4; k++) a[k] = (k + 1) * by; }
void step1(inout float a[4], uint k) { a[k] += 100; }
struct R { float a[4]; };
R make(float4 v) { R r; r.a[0] = v.x; r.a[1] = v.y; r.a[2] = v.z; r.a[3] = v.w; return r; }
typedef int three[3];
int last(three a) { return a[2]; }

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; float a[4] = { f[i] }; PUT(float4(sum(a), a[0], a[1], a[2]))
    step1(a, i & 3); PUT(float4(a[0], a[1], a[2], a[3]))
    float b[4] = a; fill(a, f[i].x); PUT(float4(a[0], a[1], a[2], a[3])) PUT(float4(b[0], b[1], b[2], b[3])) PUT(sum(b) - sum(a))
    R r = make(f[i]); PUT(float4(r.a[i & 3], r.a[1], sum(r.a), make(f[15 - i]).a[2]))
    float c[2][4] = { f[i], f[i ^ 1] }; step1(c[1], 2); PUT(float4(c[0][2], c[1][2], sum(c[1]), sum(c[0])))
    three t = { 7, 8, i }; PUT(last(t))
}
