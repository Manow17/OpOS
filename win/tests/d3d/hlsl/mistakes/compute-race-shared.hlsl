// profile cs_5_0
groupshared uint a; [numthreads(8, 1, 1)] void main(uint i : SV_GroupIndex) { a = i; }
