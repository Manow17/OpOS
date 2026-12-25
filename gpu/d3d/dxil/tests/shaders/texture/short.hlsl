// Textures and buffers with a format, read and written in 16 bits.
// run cs_6_2 -enable-16bit-types
// out u0:1024 u4:1024 u6
Texture2D<float16_t4> B : register(t7); Texture2D<uint16_t> N : register(t14); Buffer<float16_t2> F : register(t4); Buffer<uint16_t> M : register(t3); SamplerState Point : register(s1);
RWTexture2D<float16_t4> U : register(u4); RWTexture1D<uint16_t> V : register(u6); RWBuffer<int16_t> W : register(u10);
RWByteAddressBuffer O : register(u0);

[numthreads(64, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    uint2 p = uint2(i & 7, i >> 3); float16_t4 a = B.SampleLevel(Point, (p + 0.5) / 16, 0) + B.Load(int3(p, 1)) * (float16_t)0.5, b = B.GatherRed(Point, (p + 0.75) / 16);
    O.Store<uint16_t4>(i * 16, asuint16(i & 1 ? a : b)); O.Store2(i * 16 + 8, uint2((uint)asuint16(F[i].y) | (uint)(uint16_t)W[i] << 16, (uint)N[p] | (uint)M[i] << 16));
    if (i & 1) U[p] = float16_t4(i, 0.25, -1, 100); if (i < 8) V[i] = (uint16_t)(i * 9000);
}
