// What the threads of a wave do together: sums, products, extremes, bits.
// Groups of four threads: they lie in one wave, whatever its size from 4 on,
// as lanes 0 to 3, and no other thread with them.
// run cs_6_0 -O0
// groups 8 1 1
// out u0:2048
ByteAddressBuffer T : register(t0);
RWByteAddressBuffer O : register(u0);

[numthreads(4, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    uint w = T.Load(1024 + i * 4), at = i * 64; int n = (int)w; float f = (int)(w & 255) - 100; bool odd = w & 1;
    O.Store4(at, uint4(WaveActiveSum(w), WaveActiveProduct(w | 1), WaveActiveMin(w), WaveActiveMax(w)));
    O.Store4(at + 16, uint4(WaveActiveMin(n), WaveActiveMax(n), WaveActiveBitAnd(w | 0xff), WaveActiveBitOr(w & 0xffff)));
    O.Store4(at + 32, uint4(WaveActiveBitXor(w), asuint(WaveActiveSum(f)), asuint(WaveActiveMin(f)), asuint(WaveActiveMax(f) + WaveActiveProduct(f / 4))));
    O.Store4(at + 48, uint4(WaveActiveCountBits(odd), WaveActiveAnyTrue(odd) | WaveActiveAllTrue(odd) << 1 | WaveActiveAllEqual(w) << 2 | WaveActiveAllEqual(i >> 2) << 3 | WaveActiveAllEqual(f * 0) << 4, WaveActiveBallot(odd).x, WaveActiveSum(n >> 8)));
}
