// profile ps_5_0
float3x4 m; float4 main(float2 a : A) : SV_Target { return mul(m, a).x; }
