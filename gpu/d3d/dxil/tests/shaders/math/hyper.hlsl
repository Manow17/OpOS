// The hyperbolic ones, on inputs from -4 to 4. WARP is off by up to 1e-3 here.
// run cs_6_3
// about 3e-3
// out u0:1024
ByteAddressBuffer T : register(t0);
RWByteAddressBuffer O : register(u0);

[numthreads(64, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    float a = asfloat(T.Load(3072 + i * 4)) * 8 - 4;
    O.Store4(i * 16, asuint(float4(sinh(a), cosh(a), tanh(a), a)));
}
