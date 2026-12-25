// profile ps_4_0 ps_5_0
cbuffer B { float a : packoffset(c0.y); float b : packoffset(c2); float2 c : packoffset(c0.z); float4x4 m : packoffset(c4); float3 d : packoffset(c3.y); float e[2] : packoffset(c9); };
float4 main() : SV_Target { return b + c.y + m._m00 + d.z + e[1]; }
