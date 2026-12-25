// profile ps_4_0 ps_5_0
// Types of another least precision begin a register of their own.
cbuffer B { min16float a; float b; min16float2 c; min16int d; min16uint e; min10float f; min10float g; min12int h; min16int i; int j; uint k; min12int3 l; min16float2x2 m; min16float n; float o; };
float4 main() : SV_Target { return a + b + c.y + d + e + f + g + h + i + j + k + l.z + m._m11 + n + o; }
