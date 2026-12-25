// profile cs_4_0
RWStructuredBuffer<uint> a : register(u0);
RWStructuredBuffer<uint> b : register(u1);

[numthreads(1, 1, 1)]
void main() { a[0] = 1; b[0] = 1; }
