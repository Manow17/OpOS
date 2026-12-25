// profile vs_5_0
// flags 8
// The flag that makes rows the default.
cbuffer B { float2x3 a; column_major float2x3 b; row_major float2x3 c; float4x1 d; float1x4 e; float f; };
float4 main() : SV_Position { return a._m12 + b._m12 + c._m12 + d._m30 + e._m03 + f; }
