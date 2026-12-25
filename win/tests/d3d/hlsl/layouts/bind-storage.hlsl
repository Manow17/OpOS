// profile cs_5_0 cs_5_1
RWBuffer<int3> bu;
RWTexture3D<float> r3;
RWTexture2DArray<uint2> r2;
RWTexture1D<float> r1 : register(u5);
RWByteAddressBuffer rb;
RWTexture1DArray<unorm float4> ra;
RWTexture2D<snorm float2> rc;
ByteAddressBuffer ba;
RWStructuredBuffer<uint> ks;

[numthreads(1, 1, 1)]
void main() {
    bu[1] = 1; r3[uint3(1, 1, 1)] = 1; r2[uint3(1, 1, 1)] = 3; r1[0] = ba.Load(4); rb.Store(4, 5); ra[uint2(1, 1)] = 0.5; rc[uint2(1, 0)] = 0.5;
    ks[ks.IncrementCounter()] = 2;
}
