// A domain shader.
// run ds_6_0
// only
struct V { float4 p : SV_Position; float2 u : U; }; struct C { float e[3] : SV_TessFactor; float i : SV_InsideTessFactor; float4 x : X; };
Texture2D<float> H : register(t13); SamplerState S : register(s0);

[domain("tri")]
V main(C c, float3 l : SV_DomainLocation, const OutputPatch<V, 3> v, uint k : SV_PrimitiveID) { V o; o.u = v[0].u * l.x + v[1].u * l.y + v[2].u * l.z; o.p = v[0].p * l.x + v[1].p * l.y + v[2].p * l.z + c.x * k; o.p.y += H.SampleLevel(S, o.u, 0); return o; }
