// stage cs
// models 4_0 4_1 5_0 5_1
// Arrays of temporaries, read and written by index.
#include "world.hlsl"
RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256;
    float4 a[8]; int2 b[6]; uint k;
    [loop] for (k = 0; k < 8; k++) a[k] = f[(k + i) & 15];
    [loop] for (k = 0; k < 6; k++) b[k] = n[(k * i) & 15].xw;
    a[i & 7].y = 3; a[i & 7].zw += a[(i + 1) & 7].xy;
    a[(i * 3 + 1) & 7] = a[i >> 1].wzyx - 1;
    b[i % 6].x = b[(i + 2) % 6].y + 1;
    b[b[i % 6].x & 3].y ^= 5;
    PUT(a[(i + 3) & 7])
    PUT(a[2] + a[i >> 1])
    PUT(-a[7 - (i & 7)])
    PUT(int4(b[i % 6], b[5 - i % 6]))
    PUT(uint4(b[(uint)b[1].x % 6], b[3]))
    float4 s = 0; int2 t = 0;
    [loop] for (k = 0; k < 8; k++) s += a[k];
    [loop] for (k = 0; k < 6; k++) t += b[k];
    PUT(s) PUT(t.xyxy)
}
