// stage cs
// models 4_0 4_1 5_0 5_1
// Code that is never reached, and values never used.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

uint side = 0;
uint dead(uint x) { return x; uint y = x / 0; return y; }

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; uint a = i; if (false) { a = 100; [loop] while (true) { } } PUT(a)
    for (uint k = 0; k < 0; k++) a = 5; PUT(a) while (false) a++; float4 unused = f[i] * 3; unused.x += a; if (a > 0 || true) a += 1; PUT(a)
    if (a < 0u) a = 9; PUT(a) PUT(dead(i)) uint b = 5; b = 6; b = i; PUT(b)
    switch (3) { case 1: a = 0; break; case 3: break; } PUT(a)
    do { a++; break; a = 0; } while (true); PUT(a) if (i >= 0) a = a; PUT(a)
}
