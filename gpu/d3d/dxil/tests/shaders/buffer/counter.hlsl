// The counter of a buffer, by one thread (down is in consume).
// run cs_6_0
// out u0:16 u1 c1
struct S { float2 a; uint2 b; };
RWStructuredBuffer<S> W : register(u1); RWByteAddressBuffer O : register(u0);

[numthreads(1, 1, 1)]
void main() {
    uint a = W.IncrementCounter(), b = W.IncrementCounter(), c = W.IncrementCounter(), d; W[a].b.x = 1; W[b].b.x = 2; W[c].a.y = 3;
    [loop] for (uint i = 0; i < 9; i++) d = W.IncrementCounter();
    O.Store4(0, uint4(a, b, c, d));
}
