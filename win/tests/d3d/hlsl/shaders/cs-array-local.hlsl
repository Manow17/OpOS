// stage cs
// models 4_0 4_1 5_0 5_1
// Arrays read and written with constant and variable indices.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; float a[5] = { 1, 2, 3, 4, 5 }; int4 b[3]; uint k = i % 5; b[0] = n[i]; b[1] = b[0] + 1; b[2] = 0;
    PUT(float4(a[k], a[0], a[4], a[(k + 1) % 5])) a[k] = 10; PUT(float4(a[0], a[1], a[2], a[3]))
    a[2] += a[k]; PUT(float4(a[2], a[4], a[k], 0)) b[i % 3].yz = 5; PUT(b[0]) PUT(b[1]) PUT(b[2])
    b[2] = b[i % 3]; PUT(b[2]) for (uint j = 0; j < 5; j++) a[j] *= j; PUT(float4(a[1], a[2], a[3], a[4]))
    a[4] = a[a[1] > 5 ? 2 : 3]; PUT(a[4])
}
