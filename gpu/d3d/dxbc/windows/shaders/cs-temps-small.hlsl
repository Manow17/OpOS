// stage cs
// models 4_0 4_1 5_0 5_1
// Arrays of one and three components, arrays of arrays and of structures.
#include "world.hlsl"
RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

struct Pair { float2 x; uint y; };
[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256;
    uint a[16]; float3 b[4]; uint2 c[2][3]; Pair p[4]; uint k;
    [loop] for (k = 0; k < 16; k++) a[k] = (k * 7 + i) & 15;
    [loop] for (k = 0; k < 4; k++) { b[k] = f[k + i & 15].xyz; p[k].x = f[k].zw; p[k].y = k * i; }
    [loop] for (k = 0; k < 6; k++) c[k & 1][k >> 1] = uint2(k, i);
    [loop] for (k = 0; k < 15; k++) { [branch] if (a[k] > a[k + 1]) { uint t = a[k]; a[k] = a[k + 1]; a[k + 1] = t; } }
    PUT(uint4(a[0], a[i], a[a[i]], a[15]))
    b[i & 3].z = b[(i + 1) & 3].x; b[a[i] & 3].xy = 9;
    PUT(b[i >> 2].xyzx)
    PUT(b[(i + 2) & 3].zzyx)
    c[i & 1][i % 3].y += 40;
    PUT(uint4(c[(i >> 1) & 1][(i + 1) % 3], c[i & 1][i % 3]))
    p[i & 3].y += p[(i + 3) & 3].y;
    PUT(float4(p[i & 3].x, p[(i + 1) & 3].y, p[i & 3].y))
    float2 e[2] = { f[i].xy, f[i].zw };
    e[i & 1] = e[1 - (i & 1)].yx;
    PUT(float4(e[0], e[1]))
}
