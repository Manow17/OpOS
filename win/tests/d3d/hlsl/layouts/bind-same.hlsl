// profile ps_5_0
// Two of the same register, of which one is used.
Texture2D a : register(t2); Texture2D b : register(t2); cbuffer C : register(b1) { float c; } cbuffer D : register(b1) { float d; }
float4 main() : SV_Target { return b.Load(0) + c; }
