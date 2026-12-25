// profile vs_4_0 vs_5_0
// Clip and cull distances share with each other only.
struct X { float a : A; float2 c : SV_ClipDistance0; float b : B; float d : SV_CullDistance; float3 e : SV_ClipDistance1; float f : F; float4 p : SV_Position; };
X main() { return (X)0; }
