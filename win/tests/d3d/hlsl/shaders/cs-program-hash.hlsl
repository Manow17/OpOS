// stage cs
// models 4_0 4_1 5_0 5_1
// Mixing of integers, as hashes do it.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

uint rotl(uint x, uint k) { return (x << k) | (x >> (32 - k)); }
uint mix_(uint h) { h ^= h >> 16; h *= 0x85ebca6b; h ^= h >> 13; h *= 0xc2b2ae35; h ^= h >> 16; return h; }

uint hash(uint4 v, uint seed) {
    uint h = seed; for (uint k = 0; k < 4; k++) { uint x = v[k] * 0xcc9e2d51; x = rotl(x, 15) * 0x1b873593; h = rotl(h ^ x, 13) * 5 + 0xe6546b64; }
    return mix_(h ^ 16);
}

uint2 pcg(uint2 v) {
    v = v * 1664525u + 1013904223u; v.x += v.y * 1664525u; v.y += v.x * 1664525u; v = v ^ (v >> 16u); return v;
}

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; PUT(uint4(hash(n[i], 0), hash(n[i], 1), hash(i, 0), mix_(i))) PUT(uint4(pcg(uint2(i, 1)), pcg(n[i].xy)))
    uint s = i; [loop] for (uint k = 0; k < 10; k++) { s ^= s << 13; s ^= s >> 17; s ^= s << 5; s += k; } PUT(s)
}
