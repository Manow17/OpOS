// stage vs
// models 5_0
// inexact
#define t0 t3
#include "../../../../gpu/scenes/windows/common.hlsl"
#include "../../../../gpu/scenes/windows/vertex.hlsl"
struct Given { float4 p : P; uint4 n : N; };
Color main(Given g, uint n : SV_InstanceID) { return v_height(g.p, n); }
