// Shaders whose containers have different parts.
cbuffer Numbers : register(b0) { float4 a = 1; float b; };
Texture2D<float4> t : register(t0);
SamplerState s : register(s0);
RWByteAddressBuffer u : register(u0);

float4 plain(float4 p : SV_Position, float2 at : TEXCOORD0) : SV_Target { return t.Sample(s, at) * a; }
float4 corners(uint i : SV_VertexID) : SV_Position { return float4(i, b, 0, 1); }
min16float4 rough(min16float4 c : COLOR) : SV_Target { return c * 2; }
[numthreads(4, 1, 1)] void count(uint i : SV_DispatchThreadID) { double d = asdouble(i, i); u.Store2(8 * i, asuint((float)d)); }

struct Point { float4 p : P; };
struct Patch { float edges[3] : SV_TessFactor; float inside : SV_InsideTessFactor; };
Patch once(InputPatch<Point, 3> p) { Patch o; o.edges[0] = o.edges[1] = o.edges[2] = p[0].p.x; o.inside = 2; return o; }
[domain("tri")] [partitioning("integer")] [outputtopology("triangle_cw")] [outputcontrolpoints(3)] [patchconstantfunc("once")]
Point points(InputPatch<Point, 3> p, uint i : SV_OutputControlPointID) { return p[i]; }
[domain("tri")] float4 inner(Patch c, float3 at : SV_DomainLocation, const OutputPatch<Point, 3> p) : SV_Position { return p[0].p * at.x + c.edges[1]; }

[RootSignature("CBV(b0)")] float4 rooted() : SV_Target { return a; }
