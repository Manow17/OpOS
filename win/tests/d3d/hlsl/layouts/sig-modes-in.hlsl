// profile ps_4_0 ps_4_1 ps_5_0
struct X {
    float a : A; nointerpolation float b : B; noperspective float2 c : C; uint d : D; centroid float2 e : E; float2 f : F; nointerpolation int2 g : G;
    centroid float h : H; noperspective float i : I; bool j : J;
};
float4 main(X x) : SV_Target { return x.a + x.b + x.c.y + x.d + x.e.x + x.f.y + x.g.y + x.h + x.i + x.j; }
