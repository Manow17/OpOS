// profile cs_5_0
groupshared float4 a[2049];
RWBuffer<float> o;

[numthreads(1, 1, 1)]
void main(uint i : SV_GroupIndex) { a[i] = 1; o[0] = a[2048 - i].x; }
