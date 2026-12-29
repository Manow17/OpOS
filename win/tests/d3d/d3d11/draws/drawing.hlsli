struct Corner {
    float4 at : SV_Position;
    float4 colour : COLOUR;
};

cbuffer Object : register(b0) {
    float4 place;  // scale, shift
    float4 depths; // left, right, and w's of both sides
    float4 tint;
};

// A quad, some of it in colour.
Corner quad(uint id : SV_VertexID) {
    float2 to = float2(id & 1, id >> 1 & 1);
    Corner c;
    float w = to.x ? depths.w : depths.z;
    c.at = float4(((to * 2 - 1) * place.xy + place.zw) * w, (to.x ? depths.y : depths.x) * w, w);
    c.colour = float4(to, 1 - to.x, 1) * tint;
    return c;
}

// Triangles all round, one of two the other way.
Corner fan(uint id : SV_VertexID) {
    uint one = id / 3, corner = id % 3;
    if (one & 1) corner = (3 - corner) % 3;
    float turn = (one + (corner == 2)) * 0.785398;
    Corner c;
    c.at = float4(corner ? float2(cos(turn), sin(turn)) * 0.9 : 0, one / 8.0, 1);
    c.colour = float4(one & 1, corner / 2.0, one / 8.0, 1);
    return c;
}

float4 flat(Corner c) : SV_Target { return c.colour; }

float4 sided(Corner c, bool front : SV_IsFrontFace) : SV_Target { return front ? c.colour : float4(1, 1, 1, 1) - c.colour * 0.5; }

float4 holes(Corner c) : SV_Target {
    if (((uint)c.at.x / 4 + (uint)c.at.y / 4) % 2) discard;
    return c.colour;
}

struct Deep {
    float4 colour : SV_Target;
    float depth : SV_Depth;
};

Deep deep(Corner c) {
    Deep d;
    d.colour = c.colour;
    d.depth = frac(c.at.y / 16);
    return d;
}

struct Many { float4 colour[8] : SV_Target; };

Many eight(Corner c) {
    Many m;
    for (uint i = 0; i < 8; i++) m.colour[i] = float4(c.colour.xy, i / 7.0, 1 - i / 8.0);
    return m;
}

struct Two { float4 colour : SV_Target0, factor : SV_Target1; };

Two two(Corner c) {
    Two t;
    t.colour = c.colour;
    t.factor = float4(c.colour.yx, 0.5, 0.25);
    return t;
}

uint4 whole(Corner c) : SV_Target { return (uint4)(c.colour * 255); }

// To see any picture as numbers from 0 to 1.
Texture2D<float4> shown : register(t0);
Texture2D<uint4> counted : register(t0);
Texture2DMS<float4> many : register(t0);

float4 show(Corner c) : SV_Target { return saturate(shown.Load(int3(c.at.xy, 0)) * depths.x); }
float4 count(Corner c) : SV_Target { return float4(counted.Load(int3(c.at.xy, 0)) & 255) / 255; }

float4 samples(Corner c) : SV_Target {
    uint2 at = (uint2)c.at.xy;
    return many.Load(at / 2, at.x % 2 + at.y % 2 * 2);
}

float4 centred(Corner c, uint sample : SV_SampleIndex) : SV_Target { return c.colour * float4(1, 1, sample / 3.0, 1); }

struct Masked {
    float4 colour : SV_Target;
    uint mask : SV_Coverage;
};

Masked masked(Corner c, uint covered : SV_Coverage) {
    Masked m;
    m.colour = float4(covered / 15.0, c.colour.xy, 1);
    m.mask = (uint)c.at.y / 8 % 2 ? 5 : 15;
    return m;
}
