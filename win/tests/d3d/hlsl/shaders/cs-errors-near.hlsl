// stage cs
// models 4_0 4_1 5_0 5_1
// What looks wrong but is allowed.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; float a = 1; ; ; { ; } if (i) ; else { } for (;;) break; do { } while (0); PUT(a)
    int b = (int)(float)(int)f[i].x; PUT(b) uint c = -1; PUT(c)
    bool d = f[i].x; PUT((uint)d) float2 e = { 1, 2, }; PUT(e.xyxy)
    if ((a = 2) == 2) a = 3; PUT(a) PUT((((((i)))))) float q[2] = { 1, 2 }; q; q[0]; PUT(q[(((1)))])
    float3 g_ = float3((1).xx, 2); PUT(g_.xyzz)
}
