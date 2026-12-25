// profile ps_5_0
struct S { float4 a; float2 b; };
struct O { uint c : SV_Coverage; float d : SV_DepthGreaterEqual; S s : SV_Target1; float3 a[2] : SV_Target4; row_major float2x3 m : SV_Target6; uint r : SV_StencilRef; };
O main() { return (O)1; }
