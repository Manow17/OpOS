// stage cs
// models 4_0 4_1 5_0 5_1
// Switches in switches and in ifs, with names of their own, and types that are not int.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; uint r = 0;
    switch (i & 1) {
        case 0: switch (i >> 1 & 1) { case 0: r = 1; break; default: r = 2; break; } r += 10; break; case 1: if (i & 4) { r = 3; break; }
        switch (i) { case 1: r = 4; break; case 3: { uint i = 9; r = i; break; } } r += 20; break;
    }
    PUT(r) bool b = i & 1; switch (b) { case true: r++; break; case false: r += 2; break; } PUT(r)
    float x = f[i].x; switch (x) { case 1: r = 5; break; case 0: r = 6; break; } PUT(r)
    switch (i & 3) { case 0: { float x = 1; r += x; } break; case 1: { float x = 2; r += x; } break; default: ; break; } PUT(r)
    [branch] switch (i) { case 2: r = o.Load(0) * 0 + 50; break; default: break; } PUT(r)
    [flatten] switch (i & 3) { case 0: r += 1; break; case 1: r += 2; break; case 2: r += 3; break; } PUT(r)
    [forcecase] switch (i & 3) { case 0: r += 1; break; case 1: r += 2; break; default: r += 9; break; } PUT(r)
    [call] switch (i & 3) { case 0: r += 1; break; case 1: r += 2; break; default: r += 9; break; } PUT(r)
}
