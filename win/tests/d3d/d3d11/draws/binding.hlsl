struct Corner {
    float4 at : SV_Position;
    float4 colour : COLOUR;
};

Corner made(float4 at, float4 colour) {
    Corner c;
    c.at = at;
    c.colour = colour;
    return c;
}

// Vertices as they come; what a program leaves out has its default.
Corner plain(float4 at : AT, float4 colour : COLOUR) { return made(at, colour); }
Corner whole(float4 at : AT, uint4 colour : COLOUR) { return made(at, (colour & 255) / 255.0); }
Corner negative(float4 at : AT, int4 colour : COLOUR) { return made(at, (colour + 128) / 255.0); }

// Each instance somewhere else, in its own colour.
Corner many(float2 at : AT, float2 to : TO, float4 colour : COLOUR, uint instance : SV_InstanceID) {
    return made(float4(at * 0.2 + to, 0, 1), colour * float4(1, 1, instance / 8.0, 1));
}

// No vertex buffer at all.
Corner numbered(uint id : SV_VertexID, uint instance : SV_InstanceID) {
    float2 at = float2(id % 2, id / 2 % 2) * 0.4 + float2(id / 4, instance) * 0.5 - 1;
    return made(float4(at, 0, 1), float4(id % 4 / 3.0, id / 4 / 4.0, instance / 4.0, 1));
}

Corner filling(uint id : SV_VertexID) {
    float2 at = float2(id / 2, id % 2);
    return made(float4(at * float2(2, -2) + float2(-1, 1), 0, 1), float4(at, 0, 1));
}

float4 coloured(Corner c) : SV_Target { return c.colour; }

cbuffer First : register(b0) { float4 first[4]; };
cbuffer Second : register(b5) { float4 second[300]; };

float4 constants(Corner c) : SV_Target {
    uint at = (uint)c.at.x;
    return c.at.y < 32 ? first[at / 16] : second[at * 5];
}

Texture2D pictures[4] : register(t0);
Texture2D last : register(t127);
Buffer<float4> texels : register(t9);
ByteAddressBuffer raw : register(t10);
struct Item { float2 a; uint b; };
StructuredBuffer<Item> items : register(t11);
SamplerState how[4] : register(s0);
SamplerState behind : register(s15);

float4 sampled(Corner c) : SV_Target {
    float2 at = c.colour.xy * 3 - 1;
    if (c.at.x < 32) return c.at.y < 32 ? pictures[0].Sample(how[0], at) : pictures[1].Sample(how[1], at);
    return c.at.y < 32 ? pictures[2].Sample(how[2], at) : pictures[3].Sample(how[3], at);
}

float4 distant(Corner c) : SV_Target { return last.Sample(behind, c.colour.xy); }

float4 buffers(Corner c) : SV_Target {
    uint2 at = (uint2)c.at.xy;
    uint i = at.x / 4 + at.y / 4 % 4 * 16;
    if (at.y < 16) return texels[i];
    if (at.y < 32) return float4((raw.Load(i * 4) >> uint3(0, 8, 16) & 255) / 255.0, 1);
    if (at.y < 48) return float4(items[i].a, items[i].b / 64.0, 1);
    uint size, each;
    items.GetDimensions(size, each);
    uint bytes;
    raw.GetDimensions(bytes);
    uint many;
    texels.GetDimensions(many);
    return float4(size, bytes, many, 255) / 255.0;
}
