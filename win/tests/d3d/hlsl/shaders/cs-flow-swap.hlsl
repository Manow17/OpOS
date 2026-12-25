// stage cs
// models 4_0 4_1 5_0 5_1
// Values that change places from turn to turn.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; uint a = i, b = 100, c = 7; [loop] for (uint k = 0; k < i; k++) { uint t = a; a = b; b = c; c = t; } PUT(uint4(a, b, c, k))
    uint x = 0, y = 1; [loop] for (k = 0; k < i; k++) { y = x + y; x = y - x; } PUT(uint4(x, y, 0, 0))
    float4 v = f[i], w = f[15 - i]; [loop] for (k = 0; k <= i % 3; k++) { float4 t = v; v = w.yzwx; w = t; } PUT(v) PUT(w)
    int p = 1, q = 1; [loop] do { int t = p + q; p = q; q = t; } while (q < (int)i * 10); PUT(int4(p, q, 0, 0))
}
