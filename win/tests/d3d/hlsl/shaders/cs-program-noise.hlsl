// stage cs
// models 4_0 4_1 5_0 5_1
// Noise on a grid from a table of permutations.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

static const uint perm[16] = { 7, 2, 13, 4, 0, 15, 9, 11, 1, 8, 6, 14, 3, 10, 5, 12 };

float grad(uint h, float2 p) {
    switch (h & 3) { case 0: return p.x + p.y; case 1: return -p.x + p.y; case 2: return p.x - p.y; default: return -p.x - p.y; }
}

float noise(float2 p) {
    int2 c = (int2)floor(p); float2 q = frac(p), u = q * q; uint a = perm[c.x & 15] + c.y, b = perm[(c.x + 1) & 15] + c.y;
    return lerp(lerp(grad(perm[a & 15], q), grad(perm[b & 15], q - float2(1, 0)), u.x),
        lerp(grad(perm[(a + 1) & 15], q - float2(0, 1)), grad(perm[(b + 1) & 15], q - 1), u.x), u.y);
}

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; PUT(float4(noise(f[i].xy), noise(f[i].zw), noise(f[i].xy * 2), noise(i * 0.25)))
    float r = 0, w = 1; for (uint k = 0; k < 3; k++) { r += noise(f[i].yz * w) * w; w *= 0.5; } PUT(r)
}
