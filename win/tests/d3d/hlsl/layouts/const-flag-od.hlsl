// profile ps_5_0
// flags 4
// Without optimisation more counts as used.
cbuffer B { float4 a[2]; float4x4 m; float u; float v; float w; }
float4 main() : SV_Target { float x = w; return v * 0; }
