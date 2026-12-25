// A triangle without a vertex buffer; the colours are its corners'.
struct Corner {
    float4 at : SV_Position;
    float4 colour : COLOUR;
};

Corner corners(uint id : SV_VertexID) {
    static const float2 AT[3] = { { 0, 0.875 }, { 0.875, -0.75 }, { -0.875, -0.75 } };
    Corner c;
    c.at = float4(AT[id], 0, 1);
    c.colour = float4(id == 0, id == 1, id == 2, 1);
    return c;
}

float4 colours(Corner c) : SV_Target {
    return c.colour;
}
