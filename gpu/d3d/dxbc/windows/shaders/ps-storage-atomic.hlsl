// stage ps
// models 5_0 5_1
// Atomic changes from pixels; discarded ones make none.
#include "world.hlsl"

RWStructuredBuffer<uint> many : register(u4);
RWStructuredBuffer<uint> more : register(u5);
uint4 main(Pixel p) : SV_Target {
    uint2 k = p.at.xy;
    uint old;
    if (k.x == 2) discard;
    InterlockedAdd(many[0], k.x + 1);
    InterlockedMax(many[1], k.y * 100);
    InterlockedOr(many[2], 1u << k.x);
    InterlockedAdd(more[k.x + k.y * 8], 5, old);
    return uint4(old, more[k.x + k.y * 8], k);
}
