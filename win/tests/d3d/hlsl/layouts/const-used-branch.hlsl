// profile vs_5_0
cbuffer A { float4 a; float4 b; float4 c; int k[3]; };
float4 more(float4 x) { return x + c; }
float4 main(uint i : I) : SV_Position { float4 r = a; if (i == 9999) r = more(r); [loop] for (uint j = 0; j < i; j++) r += k[j % 3]; return r; }
