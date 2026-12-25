// stage cs
// models 4_0 4_1 5_0 5_1
// Indices worked out by functions, and arrays indexed by arrays.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

uint wrap(int k) { return (uint)k & 3; }
static const uint next[4] = { 2, 3, 1, 0 };

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; float a[4] = { 10, 20, 30, 40 }; uint k = i & 3; PUT(float4(a[wrap((int)k - 1)], a[wrap(k + 1)], a[next[k]], a[next[next[k]]]))
    a[next[k]] = a[wrap(k + 2)]; PUT(float4(a[0], a[1], a[2], a[3]))
    uint c[4] = { 2, 3, 1, 0 }; c[c[k]] = k; PUT(uint4(c[0], c[1], c[2], c[3])) PUT(uint4(next[c[k]], c[next[k]], next[wrap(i + 1)], next[3 - k]))
    PUT(f[next[k] * 2 + 1]) PUT(n[c[k] + next[k]])
}
