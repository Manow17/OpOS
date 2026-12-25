// stage cs
// models 4_0 4_1 5_0 5_1
// while and do.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; uint s = i, k = 0; while (s > 0) { s >>= 1; k++; } PUT(uint4(s, k, 0, 0))
    do { k += 3; } while (k < 10); PUT(k) do k++; while (false); PUT(k)
    while (k < 30) if (k & 1) k += 5; else k++; PUT(k) uint a = 48, b = i * 6 + 6; while (b != 0) { uint t = a % b; a = b; b = t; } PUT(a)
    uint x = i + 1, c = 0; [loop] while (x != 1 && c < 50) { x = x & 1 ? x * 3 + 1 : x / 2; c++; } PUT(uint4(x, c, 0, 0))
    do { x *= 2; if (x > 40) break; if (x & 8) continue; x++; } while (x < 100); PUT(x)
    uint z = 0; while (true) { z++; if (z == i) break; if (z > 10) break; } PUT(z)
}
