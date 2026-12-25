// A vertex shader that chooses the layer and the viewport, and variable rate.
// run 6_4
// only
// draw 3 1
struct V { float4 p : SV_Position; uint r : SV_RenderTargetArrayIndex; uint v : SV_ViewportArrayIndex; uint s : SV_ShadingRate; };
V vs(uint i : SV_VertexID, uint n : SV_InstanceID) { V v; v.p = float4(i == 1 ? 3 : -1, i == 2 ? -3 : 1, 0.5, 1); v.r = n; v.v = n & 1; v.s = 5; return v; }
float4 ps(V v) : SV_Target { return float4(v.r, v.v, v.s, 1); }
