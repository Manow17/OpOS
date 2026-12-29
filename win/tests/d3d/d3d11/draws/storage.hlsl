#include "drawing.hlsli"

cbuffer Numbers : register(b1) { uint4 number; };

RWByteAddressBuffer raw : register(u0);
RWStructuredBuffer<uint2> items : register(u1);
AppendStructuredBuffer<uint> list : register(u2);
ConsumeStructuredBuffer<uint> taken : register(u3);
RWTexture2D<float4> drawn : register(u4);
RWBuffer<uint> typed : register(u5);
groupshared uint shared_sum;

[numthreads(8, 8, 1)] void paint(uint3 id : SV_DispatchThreadID, uint3 group : SV_GroupID, uint index : SV_GroupIndex) {
    drawn[id.xy] = float4(id.xy / 63.0, index / 63.0, 1);
    if (index == 0) raw.Store(group.x * 4 + group.y * 32, group.x + group.y * 100 + number.x);
}

[numthreads(16, 1, 1)] void add(uint3 id : SV_DispatchThreadID, uint index : SV_GroupIndex) {
    uint before;
    if (index == 0) shared_sum = 0;
    GroupMemoryBarrierWithGroupSync();
    InterlockedAdd(shared_sum, index + 1);
    GroupMemoryBarrierWithGroupSync();
    raw.InterlockedAdd(256, shared_sum, before);
    raw.InterlockedMax(260, id.x * 3);
    raw.InterlockedXor(264, id.x);
    typed[id.x] = typed[id.x] + id.x;
}

[numthreads(4, 1, 1)] void append(uint3 id : SV_DispatchThreadID) {
    list.Append(id.x + number.x);
    items[items.IncrementCounter()] = uint2(id.x, 7);
}

[numthreads(2, 1, 1)] void consume(uint3 id : SV_DispatchThreadID) { typed[32 + taken.Consume() % 32] = 1; }

// Steps of a chain: each reads what the one before wrote.
[numthreads(8, 8, 1)] void blur(uint3 id : SV_DispatchThreadID) {
    int2 at = id.xy;
    drawn[at] = (shown.Load(int3(at, 0)) + shown.Load(int3(max(at - 3, 0), 0)) + shown.Load(int3(min(at + 3, 63), 0))) / 3;
}

// Pixel shaders that write beside their targets.
RWTexture2D<float4> beside : register(u1);
RWByteAddressBuffer tally : register(u2);

float4 writes(Corner c) : SV_Target {
    uint before;
    tally.InterlockedAdd((uint)c.at.x / 16 * 4, 1, before);
    beside[(uint2)c.at.yx] = c.colour;
    return c.colour.zyxw;
}

void only(Corner c) {
    uint before;
    tally.InterlockedAdd(64, 1, before);
    beside[(uint2)c.at.xy] = float4(c.colour.xy, 1, 1);
}
