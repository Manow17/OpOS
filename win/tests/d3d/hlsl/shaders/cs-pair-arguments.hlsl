// stage cs
// models 4_0 4_1 5_0 5_1
// Arguments of every type for a parameter of every type.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

float a(float x) { return x + 0.5; }
int b(int x) { return x / 2; }
uint c(uint x) { return x / 2; }
bool d(bool x) { return !x; }

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; float p = f[i].x; int q = n[i].x; uint r = i; bool s = i & 2; PUT(float4(a(p), a(q), a(r), a(s))) PUT(int4(b(p), b(q), b(r), b(s)))
    PUT(uint4(c(abs(p)), c(q), c(r), c(s))) PUT(uint4(d(p), d(q), d(r), d(s))) PUT(float4(a(1), a(-1), a(1.5), a(true)))
    PUT(int4(b(3), b(-3), b(3.9), b(true))) PUT(uint4(c(3), c(-3), c(3.9), c(true))) PUT(uint4(d(0), d(-1), d(0.25), d(false)))
}
