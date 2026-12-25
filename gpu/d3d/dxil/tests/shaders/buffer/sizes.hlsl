// How large each buffer is.
// run cs_6_6
// out u0:64
struct In { float4 a; uint4 b; }; struct S { float2 a; uint2 b; };
ByteAddressBuffer T : register(t0); StructuredBuffer<In> R : register(t1); Buffer<float4> C : register(t2); Buffer<uint> N : register(t3); ByteAddressBuffer Null : register(t20);
RWByteAddressBuffer O : register(u0); RWStructuredBuffer<S> W : register(u1); RWBuffer<uint> U : register(u2); RWBuffer<float4> V : register(u3);

[numthreads(1, 1, 1)]
void main() {
    uint a, b, c, d, e, f, g, h, i, j, k;
    T.GetDimensions(a); R.GetDimensions(b, c); C.GetDimensions(d); N.GetDimensions(e); Null.GetDimensions(f); O.GetDimensions(g); W.GetDimensions(h, i); U.GetDimensions(j); V.GetDimensions(k);
    O.Store4(0, uint4(a, b, c, d)); O.Store4(16, uint4(e, f, g, h)); O.Store3(32, uint3(i, j, k));
}
