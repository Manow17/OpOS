// profile ps_4_0 ps_5_0
// What follows an array, a matrix or a struct lies in the rest of its last register.
cbuffer B {
    float a[3]; float b; float2 c[2]; float2 d; float3x3 e; float f; row_major float2x3 g; float h; float4x2 i; float j;
    struct { float2 x; } k; float2 l; struct { float3 x[2]; } m; float n; float3 o[2]; float2 p;
};
float4 main() : SV_Target { return b + d.y + f + h + j + l.x + n + p.y; }
