// stage cs
// models 4_0 4_1 5_0 5_1
// Vectors with an index. Only an index the compiler can work out may stand in a place.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; float4 a = f[i]; uint k = i & 3, m = (i >> 2) & 3, j; PUT(float4(a[0], a[1], a[2], a[3])) PUT(a[k]) PUT(a.wzyx[k])
    PUT(float4(f[i][k], f[k][m], a.zyx[k % 3], (a + 1)[k]))
    for (j = 0; j < 4; j++) if (j != k) a[j] = j; PUT(a)
    a[3] = a[0]; PUT(a) a[2]++; a[1 + 2] -= 5; PUT(a) j = 1; a[j] = a[k]; j++; a[j] *= 2; PUT(a)
    for (j = 0; j < 3; j++) a[j + 1] += a[j]; PUT(a) for (j = 0; j < k; j++) a[3 - j] = 9; PUT(a)
    int3 b = n[i].xyz; b[2] -= b[i % 3]; PUT(b.xyzz) bool4 c = false; for (j = 0; j < 4; j++) c[j] = j >= k; PUT(uint4(c))
    c[1] = !c[m]; PUT(uint4(c[k], c[0], c[1], c[m])) PUT(n[i][k] + n[k][m])
}
