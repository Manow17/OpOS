// profile cs_5_0
struct S { float a; Texture2D t; float b; SamplerState s; };
groupshared S x; [numthreads(1, 1, 1)] void main() { }
