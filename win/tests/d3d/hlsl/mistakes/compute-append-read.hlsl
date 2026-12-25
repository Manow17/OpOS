// profile cs_5_0
AppendStructuredBuffer<uint> t; [numthreads(8, 1, 1)] void main(uint i : SV_DispatchThreadID) { t[i] = 1; }
