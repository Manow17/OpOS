// profile ps_5_0
// Values inside a cbuffer, a tbuffer, structs and arrays; those that are not given.
struct X { float a; float3x2 b; };
cbuffer B { X x[2] = { 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14 }; float y = 9; float none; double z = 1.5; float2 l[2][2] = { { { 1, 2 }, { 3, 4 } }, { 5, 6, 7, 8 } }; };
tbuffer T { float t = 3; int4 k = { 1, -2, 3, -4 }; };
float4 main() : SV_Target { return x[1].b._m21 + y + none + (float)z + l[1][1].y + t + k.w; }
