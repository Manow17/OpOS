// stage cs
// models 4_0 4_1 5_0 5_1
// Static variables, of the file and of functions, keep their values.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

static int total = 5;
static float4 last = 1;
static float table[3] = { 1, 2, 3 };
int bump(int by) { total += by; return total; }
uint count() { static uint seen = 10; seen += 2; return seen; }
uint other() { static uint seen = 100; return ++seen; }
void keep(float4 v) { last = last.yzwx + v; }
float take(uint k) { table[k % 3] += k; return table[(k + 1) % 3]; }

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; PUT(int4(bump(1), bump(i), total, 0))
    uint x = count(), y = count(); PUT(uint4(x, y, count(), other())) PUT(other())
    keep(f[i]); keep(1); PUT(last) float z = take(i); z += take(2) * 10; PUT(float4(z, table[0], table[1], table[2]))
    for (uint k = 0; k < 4; k++) bump(k * k); PUT(total)
    total = 0; PUT(bump(bump(3)))
}
