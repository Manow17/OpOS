// profile hs_5_0
struct V { float a : A; int b : B; noperspective float c : C; float3 d : D; float4 p : SV_Position; float z : Z; };
struct C { float3 d : D; int b : B; float a : A; float4 p : P; uint q : Q; };
struct K { float a : A; float e[3] : SV_TessFactor; float i : SV_InsideTessFactor; float3 b : B; float3 c : C; float3 d : D; float3 e2 : E; float f : F; };
K pc(InputPatch<V, 4> v, OutputPatch<C, 3> c, uint id : SV_PrimitiveID) { K k = (K)1; k.b = c[1].d + v[3].p.x; k.f = id; return k; }
[domain("tri")] [partitioning("fractional_even")] [outputtopology("triangle_ccw")] [outputcontrolpoints(3)] [patchconstantfunc("pc")] [maxtessfactor(9)]
C main(InputPatch<V, 4> v, uint i : SV_OutputControlPointID, uint id : SV_PrimitiveID) { C c = (C)0; c.d = v[i].d + id; return c; }
