// The arcs, on inputs from -1 to 1.
// run cs_6_6
// about 3e-4
// out u0:1024
ByteAddressBuffer T : register(t0);
RWByteAddressBuffer O : register(u0);

[numthreads(64, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    float a = asfloat(T.Load(3072 + i * 4)) * 2 - 1, b = asfloat(T.Load(512 + i * 4)), c = asfloat(T.Load(768 + i * 4));
    O.Store4(i * 16, asuint(float4(asin(a), acos(a), atan(b), atan2(b, c))));
}
