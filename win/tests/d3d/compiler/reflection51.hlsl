// Arrays of resources, spaces and buffers of 5.1.
struct Material { float4 colour; int which[3]; };
ConstantBuffer<Material> all[4] : register(b2, space5);
cbuffer One : register(b0) { float4 a; Material own; };
Texture2D sets[4][2] : register(t2, space3);
Texture2D many[90] : register(t0, space1);
SamplerState how : register(s7, space2);
RWStructuredBuffer<Material> out_there[3] : register(u1, space6);

float4 spaces(uint n : N) : SV_Target { return sets[n & 3][1].Sample(how, 0) + many[NonUniformResourceIndex(n)].Sample(how, 1) * a * all[n & 3].which[1] + own.colour; }
[numthreads(1, 1, 1)] void group(uint i : SV_GroupIndex) { out_there[2].IncrementCounter(); out_there[1][i] = own; }
