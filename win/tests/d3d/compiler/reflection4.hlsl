// What the profiles of Direct3D 10 say, and those for its older chips.
struct Inside { float2 y; row_major float3x2 m; };
cbuffer First : register(b1) { float4 a = {1, 2, 3, 4}; float3x4 turn; int2 list[3]; bool yes; Inside d; Inside ds[2]; };
cbuffer Second { float b; float unused = 5; uint3 many; };
tbuffer Third { float4 rows[4]; };
float4 loose;
struct Corner { float4 p : SV_Position; };
Texture2D plain;
SamplerState how;

float4 simple(float4 p : SV_Position, linear centroid float2 at : Place, float w : Second) : SV_Target { return plain.Load(int3(p.xy, 0)) * at.xyxy * a + rows[2] * b + mul(turn, p).xyzz * w + ds[1].m[0].xyxy; }
float4 corners(float4 p : POSITION, uint i : SV_VertexID) : SV_Position { return p * list[1].x + i; }
float4 old(float4 c : COLOR, float2 u : TEXCOORD) : SV_Target { return plain.Sample(how, u) * c + loose; }
float4 older(float4 p : POSITION) : SV_Position { return p + loose; }
[maxvertexcount(2)] void edges(line Corner p[2], inout LineStream<Corner> all) { p[1].p += b; all.Append(p[1]); all.Append(p[0]); all.RestartStrip(); }
