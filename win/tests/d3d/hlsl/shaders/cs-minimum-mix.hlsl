// stage cs
// models 5_0 5_1
// Least precisions met by others in every place.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

struct M { min16float a; min16uint2 b; min16int c[2]; };
min16float pick(min16float2 v, uint k) { return v[k]; }

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; M m; m.a = f[i].x; m.b = uint2(i, 5); m.c[0] = -3; m.c[1] = i; PUT(float4(m.a, m.b, m.c[i & 1]))
    M q = m; q.b.x += 1; PUT(uint4(q.b, q.c[1] * 2, 0)) PUT((float)pick(f[i].xy, i & 1))
    min16float s = 0; for (min16uint k = 0; k < 4; k++) s += f[i][k]; PUT((float)s) PUT((float)(i & 1 ? m.a : 2))
    min16int a = -7, b = 2; PUT(int4((int)a / b, (int)a % b, a >> 1, a * b))
    min16float2 v = 1; v.x = m.a; PUT(float4(v, v + f[i].xy)) PUT(uint4(m.a > 1, m.b == 5, m.c[0] < 0))
}
