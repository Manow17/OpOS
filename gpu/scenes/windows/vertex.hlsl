float2 corner(uint id) { return float2(id & 1, id >> 1); }
float4 place(float2 uv) { return float4(uv.x * 2 - 1, 1 - uv.y * 2, real(2), 1); }

Uv v_screen(uint id : SV_VertexID) {
    Uv o = {place(corner(id)), corner(id)};
    return o;
}

Color v_color(float4 at : I0, float4 c : I1) {
    Color o = {at, c};
    return o;
}

Color v_instances(float4 at : I0, float4 c : I1, float2 by : I2, float4 tint : I3, uint n : SV_InstanceID) {
    Color o = {float4(at.xy + by, at.zw), float4(c.rg * tint.rg, bits(n, 0, 3), c.a)};
    return o;
}

Color v_numbers(float4 at : I0, uint v : SV_VertexID, uint i : SV_InstanceID) {
    Color o = {float4(at.x, at.y - 0.5 * i, at.zw), float4(bits(v, 0, 2), bits(v, 2, 2), bits(i, 0, 2), 1)};
    return o;
}

Color v_format_f(float4 at : I0, float4 v : I1) {
    Color o = {at, v};
    return o;
}
Color v_format_u(float4 at : I0, uint4 v : I1) {
    Color o = {at, float4(v)};
    return o;
}
Color v_format_s(float4 at : I0, int4 v : I1) {
    Color o = {at, float4(v)};
    return o;
}

Layered v_layers(uint id : SV_VertexID, uint n : SV_InstanceID) {
    Layered o = {place(corner(id)), corner(id), n + word(8)};
    return o;
}
Ported v_viewports(uint id : SV_VertexID, uint n : SV_InstanceID) {
    Ported o = {place(corner(id)), corner(id), n + word(8)};
    // Direct3D 11 has no viewport whose far end is nearer: turned round here.
    if (turned.x >> o.n & 1) o.at.z = 1 - o.at.z;
    return o;
}

struct Clipped { float4 at : SV_Position; float4 c : A; float2 d : SV_ClipDistance; };
Clipped v_clip(float4 at : I0, float4 c : I1, float2 d : I2) {
    Clipped o = {at, c, d};
    return o;
}
struct Culled { float4 at : SV_Position; float4 c : A; float2 d : SV_CullDistance; };
Culled v_cull(float4 at : I0, float4 c : I1, float2 d : I2) {
    Culled o = {at, c, d};
    return o;
}

// Direct3D 11 has no size for points: a geometry shader makes the square.
struct Sized { float4 at : P; float4 c : A; float size : S; };
Sized v_points(float4 at : I0, float4 c : I1, float size : I2) {
    Sized o = {at, c, size};
    return o;
}
[maxvertexcount(4)]
void v_points_gs(point Sized p[1], inout TriangleStream<Color> to) {
    float2 half_ = p[0].size / float2(real(6), real(7)) * p[0].at.w; // the target's size
    for (uint n = 0; n < 4; n++) {
        float2 d = float2(n & 1 ? 1 : -1, n & 2 ? -1 : 1);
        Color o = {float4(p[0].at.xy + d * half_, p[0].at.zw), p[0].c};
        to.Append(o);
    }
}

Ways v_ways(float4 at : I0, float2 v : I1) {
    Ways o = {at, v, v, v, v, v, v, v};
    return o;
}

ByteAddressBuffer places : register(t108);
struct Vertex { float2 none; float4 c; };
StructuredBuffer<Vertex> vertices : register(t0);
Color v_pull(uint id : SV_VertexID) {
    Color o = {float4(asfloat(places.Load2(id * 8)), 0, 1), vertices[id].c};
    return o;
}

Texture2D<float4> heights : register(t0);
Color v_height(float4 at : I0, uint n : SV_InstanceID) {
    float4 h = heights.SampleLevel(sampler0, float2(n * 0.25 + 0.125, 0.5), 0);
    Color o = {float4(at.x + n * 0.5, at.y * h.x * 2 - 1, at.zw), float4(h.xyz, 1)};
    return o;
}
