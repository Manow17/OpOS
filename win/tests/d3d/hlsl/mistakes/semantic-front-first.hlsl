// profile ps_5_0
float4 main(bool f : SV_IsFrontFace, float4 a : A) : SV_Target { return f ? a : 1; }
