// A mesh shader, with a payload.
// run ms_6_5
// only
struct P { uint k[4]; }; struct V { float4 p : SV_Position; float2 u : U; }; struct T { uint n : SV_PrimitiveID; float3 c : C; };

[numthreads(4, 1, 1)] [outputtopology("triangle")]
void main(uint i : SV_GroupIndex, uint g : SV_GroupID, in payload P a, out vertices V v[4], out indices uint3 t[2], out primitives T p[2]) {
    SetMeshOutputCounts(4, 2); v[i].p = float4(i & 1, i >> 1, g, 1); v[i].u = a.k[i]; if (i < 2) { t[i] = uint3(0, 1, 2) + i; p[i].n = i; p[i].c = g; }
}
