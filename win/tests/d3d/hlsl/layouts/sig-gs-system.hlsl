// profile gs_4_0 gs_5_0
struct X { float a : A; uint r : SV_RenderTargetArrayIndex; uint v : SV_ViewportArrayIndex; uint b : B; float c : C; uint pi : SV_PrimitiveID; uint d : D; float4 p : SV_Position; };
[maxvertexcount(1)] void main(triangle float4 q[3] : Q, inout TriangleStream<X> s) { X x = (X)0; x.a = q[2].y; s.Append(x); }
