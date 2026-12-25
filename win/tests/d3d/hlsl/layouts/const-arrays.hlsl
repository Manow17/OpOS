// profile ps_5_0
cbuffer B { float a[1]; float b[2][3]; float c; int2 d[2][2][2]; float2x3 e[3]; float f; bool g[5]; float3 h[2]; float i; };
float4 main(nointerpolation uint i_ : I) : SV_Target { return b[1][2] + b[i_][0] + d[1][0][1].y + e[i_][1][2] + g[4] + i; }
