// stage vs
// models 5_0
// inexact
#include "../../../../gpu/scenes/windows/common.hlsl"
#include "../../../../gpu/scenes/windows/vertex.hlsl"
struct Given { float4 p : P; uint4 n : N; };
Sized main(Given g) { return v_points(g.p, g.p.wzyx, g.p.z); }
