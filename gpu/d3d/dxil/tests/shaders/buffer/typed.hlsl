// Buffers with a format, read and written.
// run cs_6_0 -O0
// out u0:2048 u2 u3 u10
Buffer<float4> C : register(t2); Buffer<uint> N : register(t3); Buffer<float2> F : register(t4);
RWBuffer<uint> U : register(u2); RWBuffer<float4> V : register(u3); RWBuffer<int> I : register(u10);
RWByteAddressBuffer O : register(u0);

[numthreads(32, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    O.Store4(i * 64, asuint(C[i])); O.Store4(i * 64 + 16, uint4(N[63 - i], asuint(F[i]), U[i]));
    O.Store4(i * 64 + 32, asuint(V[i])); O.Store4(i * 64 + 48, uint4(I[i] >> 4, asuint(C.Load(i ^ 5).y), asuint(F.Load(i ^ 9).y), N.Load(i ^ 3)));
    U[i] = i * 3; I[i] = -(int)i; if (i & 1) V[i] = float4(i, 1, 2, 3);
}
