// stage cs
// models 4_0 4_1 5_0 5_1
// Overloads told apart by what comes out of them.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

void get(out float x) { x = 1.5; }
void get(out int2 x) { x = 7; }
void get(out float x, uint k) { x = k; }
struct S { int k; void get(out int x) { x = k; } int get() { return -k; } };

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; float a; int2 b; get(a); PUT(a) get(b); PUT(b.xyxy)
    get(a, i); PUT(a) S s = { i }; int c; s.get(c); PUT(int4(c, s.get(), 0, 0))
}
