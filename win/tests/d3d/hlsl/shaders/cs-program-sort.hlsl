// stage cs
// models 4_0 4_1 5_0 5_1
// A small program: sorting pairs in a function that swaps with inout.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

struct Pair { float key; uint value; };

void order(inout Pair a, inout Pair b) {
    if (a.key > b.key || (a.key == b.key && a.value > b.value)) { Pair t = a; a = b; b = t; }
}

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; Pair p[8]; uint j, k; for (j = 0; j < 8; j++) { p[j].key = f[(i + j) & 15][j & 3]; p[j].value = j; }
    for (j = 0; j < 7; j++) for (k = 0; k < 7 - j; k++) order(p[k], p[k + 1]);
    for (j = 0; j < 8; j += 2) { PUT(float4(p[j].key, p[j].value, p[j + 1].key, p[j + 1].value)) }
}
