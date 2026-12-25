// profile ps_5_0
cbuffer B { float a; double b; float c; double2 d; float e; double3 f; float g; double h[2]; float i; double2x2 m; float k; struct { float x; double y; float z; } s; float l; };
float4 main() : SV_Target { return (float)(b + d.y + f.z + h[1] + m._m01 + s.y) + l; }
