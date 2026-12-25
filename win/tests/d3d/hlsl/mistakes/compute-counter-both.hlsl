// profile cs_5_0
RWStructuredBuffer<uint> t;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) { t.IncrementCounter(); t.DecrementCounter(); }
