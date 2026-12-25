// Quotients of doubles.
// One thread a group: with more, WARP gives some conversions of doubles the
// sign of a neighbour.
// run cs_6_0
// about 1e-6
// groups 32 1 1
// out u0:512
ByteAddressBuffer T : register(t0);
RWByteAddressBuffer O : register(u0);

[numthreads(1, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    double a = (double)asfloat(T.Load(512 + i * 4)), b = (double)asfloat(T.Load(768 + i * 4)) + 0.001L;
    O.Store4(i * 16, asuint(float4((float)(a / b), (float)rcp(b), (float)(1.0L / a), (float)(a / 3.0L))));
}
