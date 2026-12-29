// What the device is asked to take, and to refuse.
cbuffer Numbers : register(b0) { float4x4 matrices[4]; };
cbuffer More : register(b7) { float4 more; };
Texture2D<float4> picture : register(t3);
SamplerState smooth : register(s2);
RWStructuredBuffer<uint> counts : register(u1);

struct Vertex {
    float3 at : POSITION;
    float3 normal : NORMAL;
    float2 uv[2] : TEXCOORD0;
    uint4 bones : BONES;
    int side : SIDE1;
    uint number : SV_VertexID;
};
struct Corner {
    float4 at : SV_Position;
    float2 uv : TEXCOORD0;
    float3 colour : COLOR1;
};

Corner vertex(Vertex v) {
    Corner c;
    c.at = mul(float4(v.at + v.normal, 1), matrices[v.bones.x & 3]);
    c.uv = v.uv[0] + v.uv[1] * v.side;
    c.colour = more.xyz * v.number;
    return c;
}
Corner bare(uint id : SV_VertexID) { return (Corner)id; }
float4 pixel(Corner c) : SV_Target { return picture.Sample(smooth, c.uv) + float4(c.colour, 1); }
[numthreads(4, 2, 1)] void compute(uint3 id : SV_DispatchThreadID) { counts[id.x] = id.y; }

[maxvertexcount(6)] void geometry(triangle Corner c[3], inout TriangleStream<Corner> made) {
    for (int i = 0; i < 3; i++) made.Append(c[i]);
}
struct Part {
    float4 at : SV_Position;
};
[maxvertexcount(4)] void streams(point Corner c[1], inout PointStream<Corner> a, inout PointStream<Part> b) {
    a.Append(c[0]);
    Part p;
    p.at = c[0].at;
    b.Append(p);
}

struct Patch {
    float edges[3] : SV_TessFactor;
    float inside : SV_InsideTessFactor;
};
Patch constants(InputPatch<Corner, 3> p) {
    Patch f;
    f.edges[0] = f.edges[1] = f.edges[2] = f.inside = 2;
    return f;
}
[domain("tri")][partitioning("integer")][outputtopology("triangle_cw")][outputcontrolpoints(3)][patchconstantfunc("constants")]
Corner hull(InputPatch<Corner, 3> p, uint i : SV_OutputControlPointID) { return p[i]; }
[domain("tri")] Corner domain(Patch f, float3 at : SV_DomainLocation, const OutputPatch<Corner, 3> p) {
    Corner c;
    c.at = p[0].at * at.x + p[1].at * at.y + p[2].at * at.z;
    c.uv = p[0].uv, c.colour = p[0].colour;
    return c;
}
