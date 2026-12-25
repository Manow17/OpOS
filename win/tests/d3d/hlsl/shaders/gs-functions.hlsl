// stage gs
// models 4_0 4_1 5_0 5_1
// The stream handed to functions, and vertices made there.
#include "world.hlsl"

struct V { float4 p : SV_Position; float4 a : A; nointerpolation uint4 n : N; };
struct O { float4 p : SV_Position; float2 u : U; };
void put(inout TriangleStream<O> s, float4 p, float2 u) { O o; o.p = p; o.u = u; s.Append(o); }

void quad(inout TriangleStream<O> s, float4 m, float r) {
    put(s, m + float4(-r, -r, 0, 0), float2(0, 1)); put(s, m + float4(r, -r, 0, 0), 1); put(s, m + float4(-r, r, 0, 0), 0);
    put(s, m + r * float4(1, 1, 0, 0), float2(1, 0)); s.RestartStrip();
}

[maxvertexcount(8)]
void main(point V v[1], uint id : SV_PrimitiveID, inout TriangleStream<O> s) {
    quad(s, v[0].p, 0.5); if (id & 1) quad(s, v[0].a, id * 0.25);
}
