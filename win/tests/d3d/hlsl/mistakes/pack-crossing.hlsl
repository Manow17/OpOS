// profile ps_5_0
cbuffer A { float3 a : packoffset(c0.z); }; float4 main() : SV_Target { return a.x; }
