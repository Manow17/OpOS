// stage cs
// models 4_0 4_1 5_0 5_1
// precise and refactoringAllowed: a sum that keeps its order.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; precise float4 a = f[i] * 0.1; precise float b = (a.x + 1000000.0) - 1000000.0; PUT(b)
    precise float c; c = f[i].x + f[i].y + f[i].z; c += f[i].w; PUT(c)
}
