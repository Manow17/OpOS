// stage cs
// models 4_0 4_1 5_0
// As fxc has it: the place of an inout parameter is worked out twice, once to go in and once to come back; that of an out parameter once.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

static uint calls = 0;
uint next() { return calls++; }
void add(inout float x, uint by) { x += by; }
void set(out float x, uint by) { x = by; }
void step2(inout uint k, inout float x) { k++; x = k; }

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; float a[8] = { 1, 2, 3, 4, 5, 6, 7, 8 }; add(a[next()], 10); PUT(float4(a[0], a[1], a[2], calls))
    set(a[next()], 20); PUT(float4(a[1], a[2], a[3], calls))
    a[next()] += 5; PUT(float4(a[2], a[3], a[4], calls))
    a[next()]++; PUT(float4(a[3], a[4], a[5], calls)) uint k = i & 1; step2(k, a[k]); PUT(float4(a[0], a[1], a[2], a[3])) PUT(k)
    add(a[k], k); PUT(float4(a[0], a[1], a[2], a[3]))
}
