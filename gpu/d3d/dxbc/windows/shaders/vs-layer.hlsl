// stage vs
// models 5_0 5_1
// The layer and the window that a point goes to.
#include "world.hlsl"

struct Out { float4 p : SV_Position; uint layer : SV_RenderTargetArrayIndex; uint window : SV_ViewportArrayIndex; float a : A; };
Out main(Vertex v, uint i : SV_VertexID, uint k : SV_InstanceID) {
    Out r;
    r.p = v.p; r.layer = i & 1; r.window = k; r.a = i;
    return r;
}
