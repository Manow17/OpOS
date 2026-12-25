// Things put at a buffer's end, by many threads: which lies where is any, so
// all are the same; and the counter.
// run cs_6_6
// out u1 c1
struct S { float2 a; uint2 b; };
AppendStructuredBuffer<S> A : register(u1);

[numthreads(16, 1, 1)]
void main(uint i : SV_DispatchThreadID) { S s = {float2(1.5, -2), uint2(7, 8)}; if (i % 3 == 0) A.Append(s); }
