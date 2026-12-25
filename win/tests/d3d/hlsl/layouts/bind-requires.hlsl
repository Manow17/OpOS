// profile cs_5_0
RWBuffer<float> a : register(u9);
[numthreads(8, 4, 2)] void main(uint i : SV_GroupIndex) { double b = a[1]; a[i] = (float)(1 / b + fma(b, b, b)); }
