// stage gs
// models 4_0 4_1 5_0 5_1
// Layers, viewports and primitive numbers that a geometry shader gives.
#include "world.hlsl"

struct V { float4 p : SV_Position; float4 a : A; nointerpolation uint4 n : N; };

struct O {
    float4 p : SV_Position; uint layer : SV_RenderTargetArrayIndex; uint view : SV_ViewportArrayIndex; uint id : SV_PrimitiveID;
    float2 c : SV_ClipDistance;
};

[maxvertexcount(1)]
void main(point V v[1], uint id : SV_PrimitiveID, inout PointStream<O> s) {
    O o; o.p = float4(v[0].p.xy * 0.125, 0.5, 1); o.layer = id & 1; o.view = 0; o.id = id * 3; o.c = float2(v[0].p.x, 1); s.Append(o);
}
