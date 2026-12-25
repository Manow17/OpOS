// stage cs
// models 4_0 4_1 5_0 5_1
// default in the middle, shared cases, cases that do nothing, negative and unsigned cases.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; int r = 0; switch (i) { case 0: r = 1; break; case 3: case 4: case 5: r = 2; break; default: r = 3; break; case 7: r = 4; break; }
    PUT(r) switch ((int)i - 4) { case -4: r += 10; break; case -1: case 0: { r += 20; int z = r; r += z; break; } case 3: break; } PUT(r)
    switch (i & 3) { case 2 + 1: r++; break; case 1 << 1: r--; break; } PUT(r)
    switch (i) { default: r *= 2; break; } PUT(r) switch (i) { case 0xffffffff: r = 0; break; case 1u: r = 5; break; } PUT(r)
    switch (i & 1) { default: case 0: r += 3; break; case 1: r += 4; break; } PUT(r)
    switch (n[i].x) { case 0x7fffffff: r = 1; break; case -2147483647 - 1: r = 2; break; case -1: r = 3; break; } PUT(r)
    switch (5) { case 4: r = 0; break; case 5: r++; break; } PUT(r)
}
