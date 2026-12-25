// Which threads are a square: four in a row, or from model 6.6 on two and the
// two below them.
// run cs_6_0 | cs_6_6
// out u0:1536
RWByteAddressBuffer O : register(u0);

[numthreads(6, 4, 2)]
void main(uint3 p : SV_GroupThreadID, uint i : SV_GroupIndex, uint3 d : SV_DispatchThreadID) {
    O.Store4(i * 32, uint4(QuadReadAcrossX(i), QuadReadAcrossY(i), QuadReadAcrossDiagonal(i), QuadReadLaneAt(i, 0)));
    O.Store4(i * 32 + 16, uint4(p, d.x + d.y * 16 + d.z * 256));
}
