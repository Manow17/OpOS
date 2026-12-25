// Buffers in an array without end, by one number and by a number a thread.
// run cs_6_0 -O0 | cs_6_6
// out u0:512
ByteAddressBuffer T : register(t0);
RWByteAddressBuffer O : register(u0);
ByteAddressBuffer Many[] : register(t4, space1); RWByteAddressBuffer Us[4] : register(u12);
cbuffer B1 : register(b1) { uint4 c0; };

[numthreads(16, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    // Of space 1, 4 is t20, a null buffer; the last is u0, seen by t31 no more.
    uint a = Many[c0.x].Load(i * 4), b = Many[NonUniformResourceIndex(i & 7)].Load(i * 4), n; Many[NonUniformResourceIndex(i & 3)].GetDimensions(n);
    Us[NonUniformResourceIndex(i & 3)].Store(i * 4, 5);
    O.Store4(i * 32, uint4(a, b, n, Us[c0.y].Load(i * 4)));
}
