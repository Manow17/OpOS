// stage cs
// models 4_0 4_1 5_0 5_1
// What an included file defines and declares is there afterwards, and what was defined before is there in it.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

#ifndef Pixel
#define X 3
#endif
#define sample_ sample

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; PUT(X * f[i]) Vertex v = { f[i], n[i] }; PUT(v.p) PUT(v.n)
}
