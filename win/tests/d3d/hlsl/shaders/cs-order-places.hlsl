// stage cs
// models 4_0 4_1 5_0 5_1
// The right side comes before the index on the left, and the value before what is added to it.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; float a[4] = { 1, 2, 3, 4 }; uint k = 2, m = i; a[k] = k = 1; PUT(float4(a[0], a[1], a[2], k))
    a[k++] = k; PUT(float4(a[0], a[1], a[2], k)) k = 1; k += k++; PUT(k)
    k = 1; k = k++; PUT(k) k = m; uint r = k++ + k++; PUT(uint4(r, k, 0, 0))
    r = k + ++k; PUT(uint4(r, k, 0, 0)) r = k++ * k; PUT(uint4(r, k, 0, 0))
    r = k + (k = 5) * k; PUT(uint4(r, k, 0, 0)) k = m; uint4 v = uint4(k++, k++, --k, k); PUT(v)
    v.x = v.y = m; v[v.x & 0] = 9; PUT(v)
}
