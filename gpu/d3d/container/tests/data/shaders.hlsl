// The shaders whose containers lie here, compiled without reflection:
//   fxc /Qstrip_reflect /T <model> /E <entry> /Fo <file> shaders.hlsl
// vs.dxbc vs_4_0 vertex; ps.dxbc ps_5_0 pixel; gs.dxbc gs_5_0 geometry;
// ds.dxbc ds_5_0 domain; low.dxbc ps_5_0 low (minimum precision);
// end.dxbc vs_4_0 end (its last block holds 56 bytes: the sum needs one more);
// dxil.dxbc: dxc /T ps_6_0 /E pixel /Qstrip_debug /Qstrip_reflect.
struct Passed { float4 at : SV_Position; float2 uv : TEXCOORD3; nointerpolation uint n : NUMBER; };

Passed vertex(float3 at : POSITION, uint id : SV_VertexID) {
    Passed p; p.at = float4(at, 1); p.uv = at.xy * .5; p.n = id; return p;
}

float4 pixel(Passed p, bool front : SV_IsFrontFace, out float depth : SV_Depth) : SV_Target1 {
    depth = p.uv.x; return front ? float4(p.uv, p.n, 1) : p.at;
}

struct Thick { float4 at : SV_Position; uint layer : SV_RenderTargetArrayIndex; };
struct Second { float3 told : TOLD; };
[maxvertexcount(2)] void geometry(point Passed p[1], inout PointStream<Thick> a, inout PointStream<Second> b) {
    Thick t; t.at = p[0].at; t.layer = p[0].n; a.Append(t);
    Second s; s.told = p[0].uv.xyx; b.Append(s);
}

struct Patch { float edge[3] : SV_TessFactor; float inside : SV_InsideTessFactor; float4 more : MORE; };
[domain("tri")] float4 domain(Patch c, float3 w : SV_DomainLocation, const OutputPatch<Passed, 3> p) : SV_Position {
    return p[0].at * w.x + p[1].at * w.y + p[2].at * w.z + c.more;
}

min16float4 low(min16float2 a : A, min10float b : B, min16uint c : C) : SV_Target { return min16float4(a, b, c); }
float4 end(float4 a : A) : SV_Position { return a; }
