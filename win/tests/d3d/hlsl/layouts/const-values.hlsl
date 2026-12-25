// profile ps_4_0 ps_5_0
float a = 1; float3 b = { 1, 2, 3 }; float2x3 c = { 1, 2, 3, 4, 5, 6 }; row_major float2x3 d = { 1, 2, 3, 4, 5, 6 };
bool e = true; int f[3] = { 1, 2, 3 }; uint q = -1; float r = 1 + 2 * 3; int s = 3.7; bool2 u = { 0, 1 }; float4 v = float4(1, 2, 3, 4).wzyx; float w = 0.1;
float4 main() : SV_Target { return a + b.z + c._m12 + d._m12 + e + f[2] + q + r + s + u.y + v.x + w; }
