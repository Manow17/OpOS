float4 vertices(uint id : SV_VertexID) : SV_Position { return float4(id, 0, 0, 1); }
float4 pixels() : SV_Target { return 1; }
RWBuffer<uint> out_words : register(u0);
[numthreads(1, 1, 1)] void groups() { out_words[0] = 1; }
