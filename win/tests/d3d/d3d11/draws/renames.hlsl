#include "drawing.hlsli"

// A quad whose place and colour are an instance's.
Corner streamed(uint id : SV_VertexID, float4 where : PLACE, float4 colour : TINT) {
    float2 to = float2(id & 1, id >> 1 & 1);
    Corner c;
    c.at = float4((to * 2 - 1) * where.xy + where.zw, 0.5, 1);
    c.colour = colour;
    return c;
}
