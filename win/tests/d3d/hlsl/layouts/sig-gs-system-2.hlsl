// profile gs_5_0
struct X {
    uint3 a : A; uint r : SV_RenderTargetArrayIndex; uint b : B; uint v : SV_ViewportArrayIndex; uint c : C; bool f : SV_IsFrontFace; uint d : D;
    float2 e : SV_ClipDistance; float4 p : SV_Position; float g : SV_CullDistance;
};

[maxvertexcount(2)]
void main(line float4 q[2] : Q, inout LineStream<X> s) { X x = (X)0; s.Append(x); s.RestartStrip(); }
