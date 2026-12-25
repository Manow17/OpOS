// stage vs
// models 4_0 4_1 5_0 5_1
// Each way out sets the outputs anew.
#include "world.hlsl"

struct Out { float4 p : SV_Position; float2 u : U; };
Out make(float4 p, float2 u) { Out o; o.p = p; o.u = u; return o; }

Out main(Vertex v, uint i : SV_VertexID, uint k : SV_InstanceID) {
    switch (i & 3) { case 0: return make(v.p, 0); case 1: if (k) return make(v.p.wzyx, 1); break; case 2: return make(f[i >> 2], float2(i, k)); }
    Out o = make(v.p * 2, v.p.xy); if (i > 16) o.u += 100; return o;
}
