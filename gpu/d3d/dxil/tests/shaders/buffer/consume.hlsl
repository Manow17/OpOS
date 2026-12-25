// Things taken from a buffer's end, by one thread.
// run cs_6_0 -O0
// out u0:64 c1
struct S { float2 a; uint2 b; };
ConsumeStructuredBuffer<S> C : register(u1); RWByteAddressBuffer O : register(u0);

[numthreads(1, 1, 1)]
void main() { for (uint i = 0; i < 3; i++) { S s = C.Consume(); O.Store4(i * 16, uint4(asuint(s.a), s.b)); } }
