// profile vs_5_0
struct X { float a : A00; float b : a1; float c : Tex_1; float d : Tex12; float e : TEX_; float f : A7b; float4 g : sv_position; };
X main(uint i : sv_vertexid, float p : Position0) { X x = (X)0; x.a = i + p; return x; }
