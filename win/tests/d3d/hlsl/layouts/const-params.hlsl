// profile ps_4_0 ps_5_0
// Parameters of main that are uniform.
float x;
cbuffer B { float y; };
float4 main(uniform float a, uniform float3 b, float c : C, uniform float4x4 m, uniform int k[2]) : SV_Target { return a + b.y + c + m._m12 + x + y + k[1]; }
