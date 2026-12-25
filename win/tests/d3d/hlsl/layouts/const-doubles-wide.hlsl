// profile ps_5_0
cbuffer B { float3 a; double b; double c; float d; double e; double4 f; double3 g[2]; float h; struct { double x; } t[2]; float w; row_major double2x3 m; float v; double4x4 n; double1 o; };
float4 main() : SV_Target { return (float)(c + e + f.w + g[1].z + t[1].x + m._m12 + n._m33 + o) + w + v; }
