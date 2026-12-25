// profile ps_5_0 ps_4_0
// Arrays of textures among the numbers of a constant buffer begin a register.
float a0; Texture2D a1; float a2; Texture2D a3[2]; float a4;
cbuffer B { float b0; SamplerState b1; float b2; Texture2D b3[2]; float b4; };
float4 main() : SV_Target { return a0 + a2 + a4 + b0 + b2 + b4 + a1.Load(0) + a3[1].Load(0) + b3[1].Load(0); }
