// stage cs
// models 4_0 4_1 5_0 5_1
// Returns out of loops, and out of loops in loops.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

uint a(uint x) { for (uint k = 0; k < 10; k++) { if (k * k > x) return k; } return 99; }

uint b(uint x) {
    uint r = 0; for (uint j = 0; j < 4; j++) { for (uint k = 0; k < 4; k++) { r += k + j; if (r > x) return j * 16 + k; if (k > j) break; } }
    return r + 1000;
}

uint c(uint x) {
    [loop] while (true) { if (x > 40) return x; x = x * 2 + 1; if (x % 5 == 0) continue; if (x % 7 == 0) return x + 100; } return 0;
}
int find(int v, int4 w) { for (int k = 0; k < 4; k++) if (w[k] == v) return k; return -1; }

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; PUT(uint4(a(i), a(i * 7), a(i * i), a(1000))) PUT(uint4(b(i), b(i * 2), b(3), b(100))) PUT(uint4(c(i), c(i * 3), c(41), c(1)))
    PUT(int4(find(n[i].z, n[i]), find(i, int4(3, 1, 2, 7)), find(1, n[i]), 0))
}
