// Reads and writes past the end, and of nothing: zeros, and no harm.
// run cs_6_0
// out u0:1024 u1 u2 u3
struct S { float2 a; uint2 b; };
ByteAddressBuffer T : register(t0); ByteAddressBuffer Null : register(t20); Buffer<uint> N : register(t3); Buffer<float4> C : register(t2); Texture2D<float4> None : register(t15);
RWByteAddressBuffer O : register(u0); RWByteAddressBuffer Nil : register(u12); RWStructuredBuffer<S> W : register(u1); RWBuffer<uint> U : register(u2); RWBuffer<float4> V : register(u3);

[numthreads(16, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    O.Store4(i * 64, T.Load4(4096 - 16 + (i & 7) * 4)); O.Store4(i * 64 + 16, uint4(N[56 + i], asuint(C[60 + i].wx), W[i < 8 ? i : 56 + i].b.y));
    O.Store4(i * 64 + 32, uint4(U[0x10000 + i], asuint(V[62 + i].x), Null.Load(i * 4), Nil.Load(i * 4)));
    O.Store4(i * 64 + 48, uint4(T.Load(0x40000000 + i * 4), T.Load(0xffffffe0 + i * 4), asuint(None.Load(int3(i, 0, 0)).wx)));
    O.Store4(16384 + i * 16, 1); Nil.Store(i * 4, i); W[64 + i].b.x = 9; U[64 + i] = 9; V[1000 + i] = 9; S s = {float2(1, 2), uint2(3, 4)}; W[62 + i] = s;
}
