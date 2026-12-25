// stage cs
// models 4_0 4_1 5_0 5_1
// Functions that return bools, matrices and arrays inside of structs.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

bool3 test(float3 v) { return v > 0; }
float2x3 pair(float3 v) { float2x3 m; m[0] = v; m[1] = v.zyx; return m; }
struct W { int a[3]; };
W three(int x) { W w = { x, x * 2, x * 3 }; return w; }
uint2 split(uint x) { return uint2(x & 3, x >> 2); }

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; PUT(uint4(test(f[i].xyz), all(test(f[i].xyz)))) PUT(pair(f[i].xyz)[1].xyzz) PUT(pair(f[i].xyz)._m02_m10.xyxy)
    PUT(int4(three(i).a[2], three(5).a[i % 3], 0, 0)) PUT(split(i).yxyx) PUT(any(test(f[i].xyz)) ? 1 : 2)
    W w = three(i); w.a[1] = three(w.a[0]).a[2]; PUT(int4(w.a[0], w.a[1], w.a[2], 0))
}
