// profile ds_5_0
struct C { float a : A; int b : B; noperspective float c : C; float3 d : D; float4 p : SV_Position; float z : Z; float e : SV_ClipDistance; };

struct K {
    float a : A; float e[3] : SV_TessFactor; float i : SV_InsideTessFactor; float3 b : B; float3 c : C; float3 d : D; float3 e2 : E; float f : F;
};

struct O {
    float a : A; int b : B; noperspective float c : C; float3 d : D; float4 p : SV_Position; float z : Z; float e : SV_ClipDistance;
    uint r : SV_RenderTargetArrayIndex; uint q : Q; uint v : SV_ViewportArrayIndex;
};

[domain("tri")]
O main(K k, float3 l : SV_DomainLocation, const OutputPatch<C, 3> c, uint id : SV_PrimitiveID) {
    O o = (O)0; o.a = k.f + k.e[1] + c[2].z; o.d = l * c[0].p.w; o.q = id; return o;
}
