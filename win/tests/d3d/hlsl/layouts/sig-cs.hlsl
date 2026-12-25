// profile cs_4_0 cs_5_0
// None of these are in a signature.
RWStructuredBuffer<uint> o;
[numthreads(3, 2, 4)] void main(uint3 a : SV_DispatchThreadID, uint3 b : SV_GroupID, uint3 c : SV_GroupThreadID, uint d : SV_GroupIndex) { o[d] = a.x + b.y + c.z; }
