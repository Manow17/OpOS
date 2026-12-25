// profile cs_5_0
struct S { float4 a; float4 b; };
RWBuffer<S> t;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) { t[i] = (S)0; }
