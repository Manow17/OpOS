// profile ps_4_0 ps_5_0
float4 main(float a : A, float2 c : SV_ClipDistance0, float b : B, float d : SV_CullDistance, float4 p : SV_Position) : SV_Target { return a + c.y + b + d + p.z; }
