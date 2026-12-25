// profile vs_4_0 vs_5_0
cbuffer B { row_major float2x3 a; column_major float2x3 b; float2x3 c; row_major int4x2 d; int4x2 e; bool3x2 f; row_major uint2x2 g; };
float4 main() : SV_Position { return a._m12 + b._m12 + c._m12 + d._m31 + e._m31 + f._m21 + g._m10; }
