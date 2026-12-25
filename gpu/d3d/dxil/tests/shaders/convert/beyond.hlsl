// Floats to whole numbers where they do not fit: what WARP makes of them.
// run cs_6_6
// out u0:512
ByteAddressBuffer T : register(t0);
RWByteAddressBuffer O : register(u0);

[numthreads(32, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    float a = asfloat(T.Load(i * 4)); O.Store4(i * 16, uint4((int)a, (uint)a, (int)-a, (uint)(a * 0.5)));
}
