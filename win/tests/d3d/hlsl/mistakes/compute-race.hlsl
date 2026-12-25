// profile cs_5_0
RWBuffer<float> o; [numthreads(8, 1, 1)] void main(uint i : SV_GroupIndex) { o[0] = i; }
