// stage cs
// models 4_0 4_1 5_0 5_1
// Switches: cases in groups, the default in the middle or nowhere, one in another.
#include "world.hlsl"
RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

uint pick(uint x) { [forcecase] switch (x) { case 0: return 5; case 3: case 4: return x * 2; case 0x80000000: return 1; default: return 77; } }
[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256;
    uint a = 7, b = 0, c = 1;
    [forcecase] switch (i) {
        case 0: a = 1; break;
        case 1: case 2: case 9: a += i; break;
        default: a = 100; break;
        case 12: a = 5; b = 6; break;
        case 5: b = 9; break;
    }
    [forcecase] switch ((int)i - 3) {
        case -3: b += 1; break;
        case -1: [forcecase] switch (a) { case 9: b = 50; break; case 8: b = 60; break; } break;
        case 4: { if (b == 0) break; b = 3; break; }
        case 100: b = 2; break;
    }
    [branch] switch (i & 3) { case 0: c = a; break; case 1: c = b * 2; break; case 2: c = a * b; break; default: c = 0; break; }
    [flatten] switch (i % 3) { case 0: a++; break; case 1: a--; break; case 2: a ^= 1; break; }
    PUT(uint4(a, b, c, pick(i)))
    PUT(uint4(pick(n[i].x), pick(i & 4), pick(0x80000000 * (i & 1)), pick(~i)))
}
