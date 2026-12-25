// stage cs
// models 4_0 4_1 5_0 5_1
// More values alive at once than there is a wish to keep.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; float4 v[12]; uint k;
    float4 a = f[0] * i, b = f[1] + i, c = f[2] - i, d = f[3] * 2, e = f[4], g1 = f[5] + a, h = f[6] - b, j = f[7] * 0.5, l = f[8] + c, m = f[9],
        p = f[10] - d, q = f[11] + e;
    v[0] = a + q; v[1] = b + p; v[2] = c + m; v[3] = d + l; v[4] = e + j; v[5] = g1 + h; v[6] = a - b; v[7] = c - d; v[8] = e - g1; v[9] = h - j;
    v[10] = l - m; v[11] = p - q; float4 s = 0; for (k = 0; k < 12; k++) s += v[k] * (k + 1); PUT(s)
    PUT(a + b + c + d + e + g1 + h + j + l + m + p + q) PUT(v[i % 12]) PUT(v[(i * 5) % 12] - v[(i * 7) % 12])
}
