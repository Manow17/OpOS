// profile vs_5_0
void main(float4 a : A, uint i : I, out float4 b : B, out float3 c : C, out float d[3] : D, out float4x4 m : M) { b = a; c = 0; c.y = 1; for (uint k = 0; k < 3; k++) d[k] = i; m = 0; }
