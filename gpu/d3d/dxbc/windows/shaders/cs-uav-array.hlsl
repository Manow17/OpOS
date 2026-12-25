// stage cs
// models 5_1
// Arrays of storage buffers; as 5_0 with choices instead.
#include "world.hlsl"
RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

#if __SHADER_TARGET_MINOR >= 1
RWStructuredBuffer<uint> both[2] : register(u4);
uint get(uint b, uint k) { return both[b][k]; }
void set(uint b, uint k, uint v) { both[b][k] = v; }
void add(uint b, uint k, uint v) { InterlockedAdd(both[b][k], v); }
void raise(uint b, uint k, uint v) { InterlockedMax(both[NonUniformResourceIndex(b)][k], v); }
#else
RWStructuredBuffer<uint> four : register(u4);
RWStructuredBuffer<uint> five : register(u5);
uint get(uint b, uint k) { return b ? five[k] : four[k]; }
void set(uint b, uint k, uint v) { [branch] if (b) five[k] = v; else four[k] = v; }
void add(uint b, uint k, uint v) { [branch] if (b) InterlockedAdd(five[k], v); else InterlockedAdd(four[k], v); }
void raise(uint b, uint k, uint v) { [branch] if (b) InterlockedMax(five[k], v); else InterlockedMax(four[k], v); }
#endif
[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256;
    uint k = i & 1, w = 8 + (i >> 1);
    PUT(uint4(get(k, w), get(1 - k, w + 20), get(0, 60), get(1, i & 7)))
    set(k, w, i * 3);
    add(k, 50, i);
    raise(1 - k, 51, i + 1000000);
}
