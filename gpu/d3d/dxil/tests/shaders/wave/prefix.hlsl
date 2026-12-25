// What the threads before one in its wave have, and what a chosen one has.
// Groups of four threads: they lie in one wave, whatever its size from 4 on,
// as lanes 0 to 3, and no other thread with them.
// run cs_6_0
// groups 8 1 1
// out u0:1536
ByteAddressBuffer T : register(t0);
RWByteAddressBuffer O : register(u0);

[numthreads(4, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    uint w = T.Load(1024 + i * 4), at = i * 48; float f = (int)(w & 255) - 100;
    O.Store4(at, uint4(WavePrefixSum(w), WavePrefixProduct(w | 1), asuint(WavePrefixSum(f)), asuint(WavePrefixProduct(f / 4))));
    O.Store4(at + 16, uint4(WavePrefixCountBits(w & 1), WaveGetLaneIndex(), WaveIsFirstLane(), WaveGetLaneCount() >= 4));
    O.Store4(at + 32, uint4(WaveReadLaneFirst(w), WaveReadLaneAt(w, 2), asuint(WaveReadLaneAt(float2(f, i), 3).x), WaveReadLaneFirst(w > 0x80000000)));
}
