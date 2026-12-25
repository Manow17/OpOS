// Threads of a wave that have the same value, and sums over them (6.5).
// Groups of four threads: they lie in one wave, whatever its size from 4 on,
// as lanes 0 to 3, and no other thread with them.
// run cs_6_5
// groups 8 1 1
// out u0:2048
ByteAddressBuffer T : register(t0);
RWByteAddressBuffer O : register(u0);

[numthreads(4, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    uint w = T.Load(1024 + i * 4), at = i * 64; uint4 m = WaveMatch(w >> 31); float f = (int)(w & 15) - 5;
    O.Store4(at, uint4(m.x, m.y | m.z | m.w, WaveMultiPrefixSum(w, m), WaveMultiPrefixProduct(w | 1, m)));
    O.Store4(at + 16, uint4(WaveMultiPrefixBitAnd(w, m), WaveMultiPrefixBitOr(w, m), WaveMultiPrefixBitXor(w, m), WaveMultiPrefixCountBits(w & 1, m)));
    O.Store4(at + 32, uint4(asuint(WaveMultiPrefixSum(f, m)), asuint(WaveMultiPrefixProduct(f, m)), WaveMatch(f > 0).x, WaveMatch((uint64_t)w >> 30).x));
    O.Store4(at + 48, WaveMultiPrefixSum(int4(w >> 28, i, 1, -1), m));
}
