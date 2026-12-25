// stage vs
// models 5_0
// inexact
#include "../../../../gpu/scenes/windows/common.hlsl"
#include "../../../../gpu/scenes/windows/vertex.hlsl"
struct Given { float4 p : P; uint4 n : N; };
Color main(Given g, uint v : SV_VertexID, uint i : SV_InstanceID) { return v_numbers(g.p, v, i); }
