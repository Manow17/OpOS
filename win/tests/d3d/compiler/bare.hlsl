// A shader whose container the program takes apart.
cbuffer Numbers { float4 a; };
Texture2D t;
SamplerState s;
float4 lit(float2 at : TEXCOORD) : SV_Target { return t.Sample(s, at) * a; }
[numthreads(4, 2, 1)] void group(uint i : SV_GroupIndex) {}
