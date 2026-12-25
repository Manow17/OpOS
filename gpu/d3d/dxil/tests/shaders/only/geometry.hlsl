// A geometry shader: triangles made wider, and lines to a second stream.
// run gs_6_0
// only
struct V { float4 p : SV_Position; float2 u : U; }; struct L { float4 p : SV_Position; uint n : N; };
cbuffer B : register(b0) { float4 f[4]; };

[maxvertexcount(8)] [instance(2)]
void main(triangle V v[3], uint k : SV_PrimitiveID, uint n : SV_GSInstanceID, inout PointStream<V> a, inout PointStream<L> b) {
    for (uint i = 0; i < 3; i++) { V o = v[i]; o.p.xy *= f[n].x; o.u += k; a.Append(o); }
    a.RestartStrip(); if (n) { L l; l.p = v[0].p; l.n = k; b.Append(l); b.RestartStrip(); }
}
