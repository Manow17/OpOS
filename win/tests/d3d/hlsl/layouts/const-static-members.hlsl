// profile ps_5_0
cbuffer B { static float s = 2; float a; static const float k = 3; Texture2D t; const float z; int b; };
float4 main() : SV_Target { return a + s + k + t.Load(0) + b; }
