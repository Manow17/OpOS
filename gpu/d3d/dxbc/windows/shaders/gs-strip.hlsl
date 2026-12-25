// stage gs
// models 4_0 4_1 5_0 5_1
// Strips of triangles with cuts, one of too few vertices; layer, viewport and primitive number go out.
#include "world.hlsl"
struct V { float4 p : SV_Position; float4 a : A; nointerpolation uint4 n : N; };
struct O {
    float4 p : SV_Position;
    uint k : K;
    uint id : SV_PrimitiveID;
    uint layer : SV_RenderTargetArrayIndex;
    uint port : SV_ViewportArrayIndex;
};
[maxvertexcount(12)]
void main(triangle V v[3], uint id : SV_PrimitiveID, inout TriangleStream<O> s) {
    O o;
    o.id = id * 10;
    o.layer = id % 3;
    o.port = v[0].n.x & 3;
    for (uint k = 0; k < 6; k++) {
        o.p = v[k % 3].p + v[(k + 1) % 3].a * g[k & 3];
        o.k = k;
        s.Append(o);
        if (id == 2 && k == 2) s.RestartStrip();
        if (id > 4 && k == 4) return;
    }
    s.RestartStrip();
    for (k = 10; k < 10 + id % 5; k++) {
        o.p = v[k % 3].p.wzyx;
        o.k = k;
        s.Append(o);
    }
}
