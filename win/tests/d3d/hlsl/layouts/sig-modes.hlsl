// profile vs_5_0
// Only what is interpolated the same way shares a register.
struct X {
    float a : A; linear float b : B; linear centroid float c : C; centroid float d : D; noperspective centroid float e : E; centroid noperspective float f : F;
    noperspective float g : G; linear noperspective float h : H; linear sample float i : I; sample float j : J; noperspective sample float k : K;
    int l : L; nointerpolation float m : M; uint n : N; bool o : O; nointerpolation float2 p : P; float3 q : Q;
};
X main() { return (X)0; }
