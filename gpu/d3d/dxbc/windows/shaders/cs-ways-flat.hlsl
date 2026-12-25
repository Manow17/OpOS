// stage cs
// models 4_0 4_1 5_0 5_1
// Ways out without a branch around them: retc, continuec, breakc.
#include "world.hlsl"
RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256;
    uint a = 0, k, c = 0;
    PUT(f[i])
    [flatten] if (n[i].x % 5 == 1) return;
    PUT(n[i])
    [loop] for (k = 0; k < 16; k++) {
        a += k;
        [flatten] if ((k ^ i) & 1) continue;
        [flatten] if (a > 80) break;
        [flatten] if (f[k].x > f[i].y) continue;
        a += 3; c++;
        [flatten] if (a == i * 6) return;
    }
    PUT(uint4(a, k, c, 0))
    [flatten] if (!(i & 4)) return;
    PUT(uint4(i, 1, 2, 3))
}
