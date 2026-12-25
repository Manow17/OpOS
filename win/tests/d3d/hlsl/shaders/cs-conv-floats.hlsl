// stage cs
// models 4_0 4_1 5_0 5_1
// Floats that become integers go towards zero.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; float4 a = f[i] * 0.75; PUT(int4(a)) PUT(int4(-a)) PUT(uint4(abs(a))) PUT(int4(a + 0.5)) PUT(float4(int4(a)) + 1)
    PUT(1 + float4((int)a.x, (uint)abs(a.y), (int)-a.z, trunc(a.w))) PUT(int4(a.x + 100000, a.y * 4096, a.z - 0.5, a.w * 0.125))
    int k = a.x; k += 1.75; uint m = 3.99; m *= 1.5; PUT(uint4(k, m, k * 0.5, m * 0.5))
    k = 7; k *= 0.5; k -= 0.5; m = 9; m /= 2.0; PUT(uint4(k, m, 0, 0))
}
