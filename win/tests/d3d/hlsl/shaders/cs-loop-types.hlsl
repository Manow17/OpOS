// stage cs
// models 4_0 4_1 5_0 5_1
// Loop counters of odd types.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; float s = 0; for (float x = f[i].x; x < 9; x += 1.5) s += x; PUT(s)
    int t = 0; for (int2 k = int2(0, 9); k.x < k.y; k += int2(1, -1)) t += k.x * k.y; PUT(t)
    for (bool on = true; on; on = false) t++; PUT(t) uint u = 0; [loop] for (uint j = 1; j; j <<= 5) u++; PUT(uint4(u, j, 0, 0))
    struct { int a, b; } c = { 0, 10 }; [loop] for (; c.a < c.b; c.a += 3) c.b--; PUT(int4(c.a, c.b, 0, 0))
}
