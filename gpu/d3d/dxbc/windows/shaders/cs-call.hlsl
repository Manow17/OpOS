// stage cs
// models 4_0 4_1 5_0 5_1
// Subroutines, which [call] makes of the cases of a switch.
#include "world.hlsl"
RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

uint deep(uint x, uint y) {
    [call] switch (y & 3) { case 0: x += 5; break; case 1: x *= 3; break; case 2: x ^= y; break; default: x = ~x; break; }
    return x;
}
[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256;
    uint a = i; float4 v = f[i];
    [call] switch (i & 7) {
        case 0: a = deep(a, i >> 1); break;
        case 1: case 6: a += 100; v = v.wzyx; break;
        case 2: { [loop] for (uint k = 0; k < i; k++) { a += k; if (a > 30) break; } break; }
        case 3: if (i > 8) { a = 1; break; } a = 2; v.x = 0; break;
        case 4: v *= 2; break;
        default: a = deep(i, a); break;
    }
    [loop] for (uint j = 0; j < 3; j++) {
        [call] switch (a % 3) { case 0: a += 4; break; case 1: a = a * 5 + j; break; case 2: a >>= 1; break; }
    }
    PUT(uint4(a, deep(a, i), j, 0))
    PUT(v)
}
