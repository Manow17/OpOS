// The four threads of a square, without pixels.
// Groups of two by two: each is one square, in one wave.
// run cs_6_0
// groups 4 4 1
// out u0:2048
ByteAddressBuffer T : register(t0);
RWByteAddressBuffer O : register(u0);

[numthreads(2, 2, 1)]
void main(uint2 p : SV_DispatchThreadID) {
    uint i = p.y * 8 + p.x, w = T.Load(1024 + i * 4), at = i * 32; float f = i * 0.5;
    O.Store4(at, uint4(QuadReadLaneAt(w, 0), QuadReadLaneAt(w, 1), QuadReadLaneAt(w, 2), QuadReadLaneAt(w, 3)));
    O.Store4(at + 16, uint4(QuadReadAcrossX(w), QuadReadAcrossY(w), QuadReadAcrossDiagonal(w), asuint(QuadReadAcrossX(f) - QuadReadAcrossY(f))));
}
