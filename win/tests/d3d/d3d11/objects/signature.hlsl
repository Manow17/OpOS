float4 vertex(float4 at : POSITION, uint id : SV_VertexID) : SV_Position { return at * id; }
