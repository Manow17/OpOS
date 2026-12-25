// profile ps_5_0
// Matrices of one register lie like vectors, arrays and structs of one float do not.
cbuffer B {
    float a; row_major float1x3 b; float c; float3x1 d; float e; float1x1 f; float g; float1 h[1]; float i;
    struct { float x; } s; float j; struct { float x; } t;
    float k; float1x3 l; float m; row_major float3x1 n; float o; row_major float1x4 p; float q; row_major float1x2 r; float2x1 u; float v;
};
float4 main() : SV_Target { return b._m02 + d._m20 + l._m01 + n._m10 + v; }
