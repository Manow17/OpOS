// profile vs_5_0
// Storage in a stage that needs 11.1.
RWBuffer<float> a : register(u7); RWBuffer<float> b : register(u8);
float4 main() : SV_Position { a[0] = 1; b[1] = 2; return 0; }
