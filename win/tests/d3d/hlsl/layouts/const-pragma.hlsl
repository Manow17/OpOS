// profile vs_5_0
float2x3 a;
#pragma pack_matrix(row_major)
float2x3 b; column_major float2x3 c;
struct S { float2x3 d; column_major float2x3 e; };
cbuffer B { S s; float2x3 f[2]; };
#pragma pack_matrix(column_major)
cbuffer C { S t; float2x3 g; };
float4 main() : SV_Position { return a._m12 + b._m12 + c._m12 + s.d._m12 + s.e._m12 + f[1]._m12 + t.d._m12 + g._m12; }
