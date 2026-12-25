// stage vs
// models 5_0
// inexact
#include "../../../../win/tests/d3d/first/eleven.hlsl"
struct Given { float4 p : P; uint4 n : N; };
Corner main(Given g, uint id : SV_VertexID) { return corners(id % 3); }
