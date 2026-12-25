// profile cs_5_0
RWBuffer<float> t; [numthreads(8, 1, 1)] void main(uint i : SV_DispatchThreadID) { InterlockedAdd(t[i], 1); }
