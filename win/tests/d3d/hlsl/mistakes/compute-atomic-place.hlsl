// profile cs_5_0
RWBuffer<uint> t;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) { uint a = 0; InterlockedAdd(a, 1); t[i] = a; }
