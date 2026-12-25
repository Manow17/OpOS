// profile vs_5_0
// What is read by a variable index is read in every element.
float4 main(float4 a : A, float4 b : B, float4x4 m : M, float2 u[3] : U, uint i : I, uint k : K, float4 none : NONE) : SV_Position {
    float4 r = a.xxzz + b.y + m._m10 + u[i % 3].y; if (k == 2) r.x = b.w; return r;
}
