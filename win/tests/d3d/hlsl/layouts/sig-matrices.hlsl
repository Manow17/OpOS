// profile vs_4_1 vs_5_0
// A matrix takes one column of as many registers as it has.
struct X {
    float a : A; float2x3 b : B; row_major float2x3 c : C; float d : D; float3x3 e : E; row_major float3x1 f : F; float1x2 g : G;
    row_major float2x2 h : H; float i : I; float4x4 j : J; float1x1 k : K;
};
X main(X x) { return x; }
